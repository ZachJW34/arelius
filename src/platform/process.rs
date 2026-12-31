use anyhow::{Context, Result, bail, ensure};
use std::{process::Stdio, time::Duration};
use tokio::{
    io::{AsyncRead, AsyncReadExt, AsyncWriteExt},
    process::Command,
    time::timeout,
};

// Drain both pipes even after hitting the display limit so writers cannot block.
async fn read_output(mut pipe: impl AsyncRead + Unpin) -> std::io::Result<String> {
    let mut buf = vec![];
    (&mut pipe).take(16384).read_to_end(&mut buf).await?;
    let rest = tokio::io::copy(&mut pipe, &mut tokio::io::sink()).await?;
    let mut text = String::from_utf8_lossy(&buf).into_owned();
    if rest > 0 {
        text.push_str("\n[output truncated]");
    }
    Ok(text)
}

pub async fn execute(mut cmd: Command, input: Option<String>) -> Result<String> {
    #[cfg(target_os = "linux")]
    cmd.process_group(0);
    #[cfg(windows)]
    cmd.creation_flags(windows_sys::Win32::System::Threading::CREATE_NO_WINDOW);

    let mut child = cmd
        .stdin(if input.is_some() {
            Stdio::piped()
        } else {
            Stdio::null()
        })
        .stdout(Stdio::piped())
        .stderr(Stdio::piped())
        .kill_on_drop(true)
        .spawn()
        .context("could not start executable")?;
    if let Some(text) = input {
        child
            .stdin
            .take()
            .unwrap()
            .write_all(text.as_bytes())
            .await?;
    }
    #[cfg(target_os = "linux")]
    let pid = child.id().unwrap();
    let stdout = child.stdout.take().unwrap();
    let stderr = child.stderr.take().unwrap();
    let result = timeout(Duration::from_secs(30), async {
        tokio::try_join!(child.wait(), read_output(stdout), read_output(stderr))
    })
    .await;
    let Ok(result) = result else {
        #[cfg(target_os = "linux")]
        // SAFETY: the child starts its own process group; negative pid addresses that group.
        unsafe {
            libc::kill(-(pid as i32), libc::SIGKILL);
        }
        bail!("command timed out after 30 seconds");
    };
    let (status, out, err) = result?;
    let text = format!("{out}{err}");
    ensure!(status.success(), "{status}: {text}");
    Ok(text)
}
