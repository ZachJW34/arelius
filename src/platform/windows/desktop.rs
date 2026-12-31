use anyhow::{Result, ensure};
use std::{io, os::windows::io::AsRawHandle, ptr};
use tokio::net::windows::named_pipe::{
    ClientOptions, NamedPipeClient, NamedPipeServer, ServerOptions,
};
use windows_sys::Win32::{
    Foundation::{CloseHandle, LocalFree},
    Security::{
        Authorization::ConvertStringSecurityDescriptorToSecurityDescriptorW, GetTokenInformation,
        SECURITY_ATTRIBUTES, TOKEN_ELEVATION, TOKEN_QUERY, TokenElevation,
    },
    System::{
        Console::FreeConsole,
        Pipes::{GetNamedPipeClientSessionId, GetNamedPipeServerProcessId},
        RemoteDesktop::{
            ProcessIdToSessionId, WTS_CURRENT_SERVER_HANDLE, WTS_CURRENT_SESSION,
            WTS_SESSIONSTATE_UNLOCK, WTSActive, WTSFreeMemory, WTSGetActiveConsoleSessionId,
            WTSINFOEXW, WTSQuerySessionInformationW, WTSSessionInfoEx,
        },
        StationsAndDesktops::*,
        Threading::{GetCurrentProcess, OpenProcessToken},
    },
};

const PIPE: &str = r"\\.\pipe\Arelius.Desktop.v1";

pub struct Listener(String);
pub type ServiceUser = String;

impl Listener {
    pub fn bind(sid: ServiceUser) -> Result<Self> {
        ensure!(
            sid.starts_with("S-1-") && sid[2..].bytes().all(|b| b.is_ascii_digit() || b == b'-'),
            "invalid desktop SID"
        );
        Ok(Self(format!("D:P(A;;GRGW;;;{sid})")))
    }

    fn create(&self, path: &str) -> Result<NamedPipeServer> {
        let sddl: Vec<u16> = self.0.encode_utf16().chain([0]).collect();
        let mut descriptor = ptr::null_mut();
        // SAFETY: NUL-terminated SDDL; CreateNamedPipe copies the descriptor
        // before returning. Free its LocalAlloc allocation on both paths.
        unsafe {
            if ConvertStringSecurityDescriptorToSecurityDescriptorW(
                sddl.as_ptr(),
                1,
                &mut descriptor,
                ptr::null_mut(),
            ) == 0
            {
                return Err(io::Error::last_os_error().into());
            }
            let mut attrs = SECURITY_ATTRIBUTES {
                nLength: size_of::<SECURITY_ATTRIBUTES>() as u32,
                lpSecurityDescriptor: descriptor,
                bInheritHandle: 0,
            };
            let pipe = ServerOptions::new()
                .first_pipe_instance(true)
                .max_instances(1)
                .reject_remote_clients(true)
                .create_with_security_attributes_raw(path, ptr::from_mut(&mut attrs).cast());
            LocalFree(descriptor);
            Ok(pipe?)
        }
    }

    pub async fn accept(&mut self) -> Result<NamedPipeServer> {
        let pipe = self.create(PIPE)?;
        pipe.connect().await?;
        let mut session = 0;
        // SAFETY: the connected pipe remains alive throughout the query.
        ensure!(
            unsafe {
                GetNamedPipeClientSessionId(pipe.as_raw_handle(), &mut session) != 0
                    && session != 0
                    && session == WTSGetActiveConsoleSessionId()
            },
            "helper is outside the console session"
        );
        Ok(pipe)
    }
}

pub async fn connect() -> Result<NamedPipeClient> {
    // Tokio uses SECURITY_IDENTIFICATION, preventing server impersonation.
    let pipe = ClientOptions::new().open(PIPE)?;
    let mut pid = 0;
    // SAFETY: the connected pipe remains alive throughout the query.
    ensure!(
        unsafe { GetNamedPipeServerProcessId(pipe.as_raw_handle(), &mut pid) } != 0
            && pid != 0
            && Some(pid) == super::service::running_pid()?,
        "pipe does not belong to the Arelius service"
    );
    Ok(pipe)
}

pub fn prepare_desktop() -> Result<()> {
    let mut elevation = TOKEN_ELEVATION::default();
    let mut length = 0;
    let mut token = ptr::null_mut();
    // SAFETY: query only our own token, with a correctly sized output buffer.
    unsafe {
        if OpenProcessToken(GetCurrentProcess(), TOKEN_QUERY, &mut token) == 0 {
            return Err(io::Error::last_os_error().into());
        }
        let ok = GetTokenInformation(
            token,
            TokenElevation,
            ptr::from_mut(&mut elevation).cast(),
            size_of::<TOKEN_ELEVATION>() as u32,
            &mut length,
        );
        CloseHandle(token);
        ensure!(
            ok != 0 && elevation.TokenIsElevated == 0,
            "run desktop without elevation"
        );
        FreeConsole();
    }
    Ok(())
}

pub async fn session_problem() -> Option<&'static str> {
    // Check this helper's own WTS session. The input desktop is checked
    // separately, since an unlocked session can still be on the UAC desktop.
    let mut buffer = ptr::null_mut();
    let mut bytes = 0;
    // SAFETY: the successful WTS query returns a WTSINFOEXW allocation.
    // Verify size and union tag before access, then release it exactly once.
    unsafe {
        if WTSQuerySessionInformationW(
            WTS_CURRENT_SERVER_HANDLE,
            WTS_CURRENT_SESSION,
            WTSSessionInfoEx,
            &mut buffer,
            &mut bytes,
        ) == 0
            || buffer.is_null()
        {
            return Some("Windows session state unavailable.");
        }
        let info = buffer.cast::<WTSINFOEXW>();
        let unlocked = bytes as usize >= size_of::<WTSINFOEXW>()
            && (*info).Level == 1
            && (*info).Data.WTSInfoExLevel1.SessionState == WTSActive
            && (*info).Data.WTSInfoExLevel1.SessionFlags == WTS_SESSIONSTATE_UNLOCK as i32;
        WTSFreeMemory(buffer.cast());
        (!unlocked).then_some("Windows session locked or inactive.")
    }
}

pub fn problem() -> Option<&'static str> {
    let mut session = 0;
    // SAFETY: output pointers refer to initialized local storage. No switch
    // or attachment to the input desktop; the handle is query-only.
    unsafe {
        if ProcessIdToSessionId(std::process::id(), &mut session) == 0
            || session == 0
            || session != WTSGetActiveConsoleSessionId()
        {
            return Some("No active console session. Sign in locally.");
        }
        let desktop = OpenInputDesktop(0, 0, DESKTOP_READOBJECTS);
        if !desktop.is_null() {
            let mut name = [0u16; 128];
            let mut length = 0;
            let ok = GetUserObjectInformationW(
                desktop,
                UOI_NAME,
                name.as_mut_ptr().cast(),
                size_of_val(&name) as u32,
                &mut length,
            );
            CloseDesktop(desktop);
            if ok != 0
                && String::from_utf16_lossy(name.split(|c| *c == 0).next().unwrap_or_default())
                    .eq_ignore_ascii_case("Default")
            {
                return None;
            }
        }
        Some("Desktop locked or secure desktop active.")
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use tokio::io::{AsyncReadExt, AsyncWriteExt};

    #[tokio::test]
    async fn single_instance_pipe_accepts_the_selected_user() -> Result<()> {
        let output = std::process::Command::new("powershell.exe")
            .args([
                "-NoProfile",
                "-NonInteractive",
                "-Command",
                "[Security.Principal.WindowsIdentity]::GetCurrent().User.Value",
            ])
            .output()?;
        assert!(output.status.success());
        let sid = String::from_utf8(output.stdout)?;
        assert!(Listener::bind(format!("{})(A;;GA;;;WD", sid.trim())).is_err());
        let listener = Listener::bind(sid.trim().into())?;
        let path = format!("{PIPE}.{}", uuid::Uuid::new_v4());
        let mut server = listener.create(&path)?;
        assert!(listener.create(&path).is_err());
        let mut client = ClientOptions::new().open(&path)?;
        server.connect().await?;
        client.write_u32(42).await?;
        assert_eq!(server.read_u32().await?, 42);
        Ok(())
    }
}
