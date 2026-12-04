//! Guest-local runner. Swarm supplies bootstrap and assignments through the
//! app-server proxy; no provider or canonical database client is linked here.
mod artifacts;
pub mod engine;
pub mod executor;
pub mod files;
pub mod journal;
pub mod transport;
use beale_contracts::{runner::*, runner_package::RuntimeProbe};
use std::time::{SystemTime, UNIX_EPOCH};

pub fn now() -> u64 {
    SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .unwrap_or_default()
        .as_millis()
        .min(i64::MAX as u128) as u64
}
pub fn context(assignment: &Assignment, id: String) -> OperationContext {
    OperationContext {
        lease: assignment.lease.clone(),
        operation_id: id,
        config_revision: assignment.config_revision,
    }
}
pub fn probe() -> RuntimeProbe {
    let os = if cfg!(windows) {
        GuestOs::Windows
    } else if cfg!(target_os = "macos") {
        GuestOs::Macos
    } else {
        GuestOs::Linux
    };
    let architecture = if cfg!(target_arch = "aarch64") {
        Architecture::Aarch64
    } else {
        Architecture::X86_64
    };
    let powershell = std::env::var_os("SystemRoot").is_some_and(|root| {
        std::path::PathBuf::from(root)
            .join("System32/WindowsPowerShell/v1.0/powershell.exe")
            .is_file()
    });
    let default_shell = beale_tools::preferred_unix_shell()
        .and_then(beale_tools::shell_executable)
        .map(|path| path.to_string_lossy().into_owned());
    RuntimeProbe {
        launch_protocol: beale_contracts::runner_package::LAUNCH_PROTOCOL,
        protocol: VERSION,
        runner_version: env!("CARGO_PKG_VERSION").into(),
        os,
        architecture,
        bash: beale_tools::bash_executable().is_file(),
        sh: beale_tools::shell_executable("sh").is_some(),
        zsh: beale_tools::shell_executable("zsh").is_some(),
        default_shell,
        powershell,
    }
}
pub fn hello(instance: String, environment: Environment) -> anyhow::Result<Hello> {
    let probe = probe();
    anyhow::ensure!(
        if probe.os == GuestOs::Windows {
            probe.powershell
        } else {
            probe.bash || probe.sh || probe.zsh
        },
        "guest image is missing its required command shell; run --probe before launch"
    );
    let mut capabilities = vec![
        LOOP_CAPABILITY.into(),
        TOOLS_CAPABILITY.into(),
        beale_contracts::swarm::artifacts::CAPABILITY.into(),
        VERIFIER_CAPABILITY.into(),
        RUNBOOK_CAPABILITY.into(),
        SHELL_CAPABILITY.into(),
    ];
    capabilities.extend(
        beale_tools::available_shells()
            .into_iter()
            .map(|name| format!("shell.{name}")),
    );
    if let Some(shell) = probe
        .default_shell
        .as_deref()
        .and_then(|path| std::path::Path::new(path).file_name())
        .and_then(|name| name.to_str())
    {
        capabilities.push(format!("shell.default.{shell}"));
    }
    Ok(Hello {
        instance_id: instance,
        os: probe.os,
        architecture: probe.architecture,
        environment,
        capabilities,
    })
}

#[cfg(test)]
mod tests;

#[cfg(all(test, unix))]
#[test]
fn installed_unix_shell_passes_native_worker_probe_and_enrollment() {
    assert!(probe().bash || probe().sh || probe().zsh);
    assert!(hello("instance-example".into(), Environment::Container).is_ok());
}
