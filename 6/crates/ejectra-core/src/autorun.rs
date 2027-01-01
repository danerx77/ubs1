//! Reguły autorun wspólne dla GUI i CLI.

use std::path::PathBuf;
use std::process::Command;

use crate::config::{AutorunEvent, AutorunRule, Config};
use crate::device::Device;
use crate::error::{Error, Result};
use crate::glob::glob_match;

fn matches(rule: &AutorunRule, device: &Device) -> bool {
    glob_match(&rule.device, &device.display_name)
        || glob_match(&rule.device, &device.technical_name())
        || device
            .serial
            .as_deref()
            .is_some_and(|s| glob_match(&rule.device, s))
        || device
            .volumes
            .iter()
            .any(|v| glob_match(&rule.device, &v.label))
}

/// Uruchamia reguły dla zdarzenia. `BeforeEject` czeka na program i przerywa
/// odłączanie, gdy ten zakończy się błędem; pozostałe tylko startują program.
pub fn run(config: &Config, event: AutorunEvent, device: &Device) -> Result<()> {
    for rule in config
        .autorun
        .iter()
        .filter(|r| r.event == event && matches(r, device))
    {
        let root = device
            .primary_volume()
            .and_then(|v| v.root_path())
            .unwrap_or_else(|| PathBuf::from("."));
        let letter: String = root.to_string_lossy().chars().take(1).collect();
        let program = rule.command.replace("%DRIVE%", &letter);
        let mut command = Command::new(&program);
        command.args(rule.args.iter().map(|a| a.replace("%DRIVE%", &letter)));
        if rule.cwd_drive_root && event != AutorunEvent::BeforeEject {
            command.current_dir(&root);
        }
        let fail = |e: std::io::Error| Error::Other(format!("autorun {program}: {e}"));
        if event == AutorunEvent::BeforeEject {
            let status = command.status().map_err(fail)?;
            if !status.success() {
                return Err(Error::Other(format!(
                    "autorun przed odłączeniem zakończył się błędem ({status}); przerwano"
                )));
            }
        } else {
            command.spawn().map_err(fail)?;
        }
    }
    Ok(())
}
