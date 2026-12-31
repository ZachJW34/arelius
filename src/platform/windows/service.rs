use crate::{Cli, Command, config::Config, server};
use anyhow::{Context, Result, ensure};
use clap::Parser;
use std::{env, ffi::OsString, path::PathBuf, process, time::Duration};
use tokio::sync::Notify;
use windows_service::{
    define_windows_service,
    service::{
        ServiceAccess, ServiceAction, ServiceActionType, ServiceControl, ServiceControlAccept,
        ServiceErrorControl, ServiceExitCode, ServiceFailureActions, ServiceFailureResetPeriod,
        ServiceInfo, ServiceStartType, ServiceState, ServiceStatus, ServiceType,
    },
    service_control_handler::{self, ServiceControlHandlerResult},
    service_dispatcher,
    service_manager::{ServiceManager, ServiceManagerAccess},
};

const NAME: &str = "Arelius";
const ACCOUNT: &str = r"NT SERVICE\Arelius";
const DISPLAY: &str = "Arelius agent";
static STOP: Notify = Notify::const_new();

define_windows_service!(entry, service_main);

pub fn service() -> Result<()> {
    service_dispatcher::start(NAME, entry)?;
    Ok(())
}

fn service_main(_: Vec<OsString>) {
    if dispatch().is_err() {
        // If registration itself failed, let SCM observe the failed process.
        process::exit(1);
    }
}

fn dispatch() -> Result<()> {
    let handle = service_control_handler::register(NAME, |control| {
        match control {
            ServiceControl::Stop | ServiceControl::Shutdown => STOP.notify_one(),
            ServiceControl::Interrogate => (),
            _ => return ServiceControlHandlerResult::NotImplemented,
        }
        ServiceControlHandlerResult::NoError
    })?;
    let report = |current_state, code| {
        handle.set_service_status(ServiceStatus {
            service_type: ServiceType::OWN_PROCESS,
            current_state,
            controls_accepted: if current_state == ServiceState::Running {
                ServiceControlAccept::STOP | ServiceControlAccept::SHUTDOWN
            } else {
                ServiceControlAccept::empty()
            },
            exit_code: ServiceExitCode::Win32(code),
            checkpoint: 0,
            wait_hint: if current_state == ServiceState::StartPending {
                Duration::from_secs(15)
            } else {
                Duration::ZERO
            },
            process_id: None,
        })
    };
    report(ServiceState::StartPending, 0)?;
    // The SCM calls this entry point on its own thread.
    let result = tokio::runtime::Runtime::new()?.block_on(async {
        let cli = Cli::parse();
        let Command::Service { web, desktop_user } = cli.command else {
            unreachable!()
        };
        let config = Config::load(&cli.config)?;
        let serving = server::serve(config, web, &cli.config, Some(desktop_user), || {
            report(ServiceState::Running, 0)?;
            Ok(())
        });
        tokio::select! {
            result = serving => result,
            _ = STOP.notified() => Ok(()),
        }
    });
    report(ServiceState::Stopped, if result.is_ok() { 0 } else { 1064 })?;
    Ok(())
}

fn manager(access: ServiceManagerAccess) -> Result<ServiceManager> {
    Ok(ServiceManager::local_computer(
        None::<&str>,
        ServiceManagerAccess::CONNECT | access,
    )?)
}

pub(super) fn running_pid() -> Result<Option<u32>> {
    let status = manager(ServiceManagerAccess::empty())?
        .open_service(NAME, ServiceAccess::QUERY_STATUS)?
        .query_status()?;
    ensure!(
        status.current_state == ServiceState::Running,
        "agent not running"
    );
    Ok(status.process_id)
}

// Use the built-in ScheduledTasks module. Dynamic paths are passed as data,
// never interpolated into the script or evaluated by a shell.
fn powershell(script: &str) -> Result<process::Command> {
    let mut ps = process::Command::new(
        PathBuf::from(env::var_os("SystemRoot").context("missing SystemRoot")?)
            .join(r"System32\WindowsPowerShell\v1.0\powershell.exe"),
    );
    ps.args([
        "-NoProfile",
        "-NonInteractive",
        "-Command",
        &format!("$ErrorActionPreference='Stop'; {script}"),
    ]);
    Ok(ps)
}

fn run(command: &mut process::Command) -> Result<()> {
    ensure!(command.status()?.success(), "Windows setup command failed");
    Ok(())
}

pub fn install(config: PathBuf, web: PathBuf) -> Result<()> {
    let exe = env::current_exe()?;
    let data = config.parent().context("missing private data directory")?;
    let files = [
        config.clone(),
        config.with_extension("sqlite3"),
        config.with_extension("sqlite3.key"),
    ];
    for entry in std::fs::read_dir(data)? {
        let entry = entry?;
        ensure!(
            entry.file_type()?.is_file() && files.contains(&entry.path()),
            "use a dedicated private directory containing only the TOML, SQLite database and key"
        );
    }
    let identity = powershell(r#"
        if (Get-ScheduledTask -TaskName 'Arelius Desktop' -TaskPath '\' -ErrorAction SilentlyContinue) {
            throw 'Arelius Desktop is already installed'
        }
        [Security.Principal.WindowsIdentity]::GetCurrent().User.Value
    "#)?.output()?;
    ensure!(
        identity.status.success(),
        "cannot identify installer or desktop task already exists"
    );
    let sid = String::from_utf8(identity.stdout)?;
    super::Listener::bind(sid.trim().into())?;
    let info = ServiceInfo {
        name: NAME.into(),
        display_name: DISPLAY.into(),
        service_type: ServiceType::OWN_PROCESS,
        start_type: ServiceStartType::AutoStart,
        error_control: ServiceErrorControl::Normal,
        executable_path: exe.clone(),
        launch_arguments: vec![
            "--config".into(),
            config.clone().into_os_string(),
            "service".into(),
            "--desktop-user".into(),
            sid.trim().into(),
            "--web".into(),
            web.into_os_string(),
        ],
        dependencies: vec![],
        account_name: Some(ACCOUNT.into()),
        account_password: None,
    };
    let service = manager(ServiceManagerAccess::CREATE_SERVICE)?.create_service(
        &info,
        ServiceAccess::CHANGE_CONFIG | ServiceAccess::START | ServiceAccess::DELETE,
    )?;
    let setup = (|| -> Result<()> {
        service.update_failure_actions(ServiceFailureActions {
            reset_period: ServiceFailureResetPeriod::After(Duration::from_secs(86400)),
            reboot_msg: None,
            command: None,
            actions: Some(vec![ServiceAction {
                action_type: ServiceActionType::Restart,
                delay: Duration::from_secs(5),
            }]),
        })?;
        service.set_failure_actions_on_non_crash_failures(true)?;
        run(powershell(include_str!("install.ps1"))?
            .env("ARELIUS_EXE", exe)
            .env("ARELIUS_DATA", data))?;
        Ok(())
    })();
    if let Err(e) = setup {
        service.delete()?;
        return Err(e);
    }
    run(&mut powershell(
        "Start-Service Arelius; Start-ScheduledTask -TaskName 'Arelius Desktop' -TaskPath '\\'",
    )?)
    .context("installed but startup failed; check the port, data permissions and service-status")?;
    Ok(())
}

pub fn uninstall() -> Result<()> {
    let service = manager(ServiceManagerAccess::empty())?
        .open_service(NAME, ServiceAccess::QUERY_CONFIG | ServiceAccess::DELETE)?;
    ensure!(
        service.query_config()?.display_name == DISPLAY,
        "refusing to remove unmanaged service"
    );
    run(&mut powershell(
        r#"
        Stop-Service Arelius
        $task = Get-ScheduledTask -TaskName 'Arelius Desktop' -TaskPath '\' -ErrorAction SilentlyContinue
        if ($task) {
            $task | Stop-ScheduledTask
            $task | Unregister-ScheduledTask -Confirm:$false
        }
        $key = 'HKLM:\SYSTEM\CurrentControlSet\Services\Arelius'
        $data = Get-ItemPropertyValue -LiteralPath $key -Name AreliusData
        if (Test-Path -LiteralPath $data -PathType Container) {
            & "$env:SystemRoot\System32\icacls.exe" $data /remove:g 'NT SERVICE\Arelius'
            if ($LASTEXITCODE) { throw 'Cannot revoke service access to the data directory' }
        }
    "#,
    )?)?;
    service.delete()?;
    Ok(())
}

pub fn service_status() -> Result<()> {
    run(&mut powershell(
        r#"
        Get-CimInstance Win32_Service -Filter "Name='Arelius'" |
            Format-List State,StartMode,StartName,ProcessId,ExitCode,PathName
        Get-ScheduledTask -TaskName 'Arelius Desktop' -TaskPath '\' | Format-List State,TaskName
        Get-Process arelius -ErrorAction SilentlyContinue | Format-Table Id,SessionId
    "#,
    )?)
}
