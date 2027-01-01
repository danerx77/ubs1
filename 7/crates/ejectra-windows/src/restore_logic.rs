//! Czysta logika przywracania (bez Win32) — testy działają na każdym systemie.

#![cfg_attr(not(windows), allow(dead_code))]

/// usbiodef.h: `USB_HUB_CYCLE_PORT` = 273, `USB_CTL(id)` =
/// `CTL_CODE(FILE_DEVICE_USB = 0x22, id, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
pub const IOCTL_USB_HUB_CYCLE_PORT: u32 = 0x0022_0444;

/// Nazwa zadania w Harmonogramie zadań.
pub const TASK_NAME: &str = "Ejectra Przywracanie";

/// Kopia programu w `Program Files` uruchamiana przez zadanie. Numer rośnie, gdy zmienia się
/// logika przywracania (wtedy program sam poprosi o ponowne włączenie).
pub const HELPER_EXE: &str = "ejectra-przywroc-2.exe";

/// Kopie pomocnika ze starszych wersji — sprzątane przy włączaniu i wyłączaniu.
pub const OLD_HELPERS: [&str; 1] = ["ejectra-przywroc-1.exe"];

/// Usługi, które oznaczają „to jest pamięć masowa USB”.
pub fn is_storage_service(service: &str) -> bool {
    service.eq_ignore_ascii_case("USBSTOR") || service.eq_ignore_ascii_case("UASPSTOR")
}

/// Programy, których nigdy nie kończymy i którym nie zamykamy plików.
pub fn is_protected_process(name: &str) -> bool {
    let name = name.to_ascii_lowercase();
    // Sama Ejectra może działać z pendrive'a (tryb przenośny).
    name.starts_with("ejectra")
        || [
            "explorer.exe",
            "csrss.exe",
            "smss.exe",
            "wininit.exe",
            "winlogon.exe",
            "services.exe",
            "lsass.exe",
            "svchost.exe",
            "dwm.exe",
        ]
        .contains(&name.as_str())
}

/// Zlecenie dla pomocnika z uprawnieniami (jedyne, co potrafi zrobić bez pytania UAC).
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Request {
    Return(String),
    Eject {
        device: String,
        force: bool,
        power_off: bool,
        close_windows: bool,
        kill_programs: bool,
    },
    CloseFile {
        pid: u32,
        handle: u64,
        path: String,
    },
    Kill {
        pid: u32,
        /// Nanosekundy od 1970 — ochrona przed ponownym użyciem PID.
        started: u64,
        name: String,
        path: String,
    },
    Disable(String),
    Enable(String),
}

impl Request {
    /// Format: numer zlecenia, czynność i pola — każde w osobnej linii.
    pub fn encode(&self, nonce: &str) -> Option<String> {
        let bit = |b: &bool| if *b { "1" } else { "0" }.to_owned();
        let fields: Vec<String> = match self {
            Request::Return(id) => vec!["return".into(), id.clone()],
            Request::Eject {
                device,
                force,
                power_off,
                close_windows,
                kill_programs,
            } => vec![
                "eject".into(),
                device.clone(),
                bit(force),
                bit(power_off),
                bit(close_windows),
                bit(kill_programs),
            ],
            Request::CloseFile { pid, handle, path } => vec![
                "close-file".into(),
                pid.to_string(),
                handle.to_string(),
                path.clone(),
            ],
            Request::Kill {
                pid,
                started,
                name,
                path,
            } => vec![
                "kill".into(),
                pid.to_string(),
                started.to_string(),
                name.clone(),
                path.clone(),
            ],
            Request::Disable(id) => vec!["disable".into(), id.clone()],
            Request::Enable(id) => vec!["enable".into(), id.clone()],
        };
        // Znak nowej linii w polu pozwoliłby dopisać własne pola.
        if fields.iter().any(|f| f.chars().any(|c| c.is_control())) {
            return None;
        }
        Some(format!("{nonce}\n{}", fields.join("\n")))
    }

    pub fn decode(text: &str) -> Option<(String, Request)> {
        let lines: Vec<&str> = text.split('\n').collect();
        let (nonce, rest) = lines.split_first()?;
        let flag = |s: &str| match s {
            "1" => Some(true),
            "0" => Some(false),
            _ => None,
        };
        let request = match rest {
            ["return", id] => Request::Return((*id).into()),
            ["eject", device, a, b, c, d] => Request::Eject {
                device: (*device).into(),
                force: flag(a)?,
                power_off: flag(b)?,
                close_windows: flag(c)?,
                kill_programs: flag(d)?,
            },
            ["close-file", pid, handle, path] => Request::CloseFile {
                pid: pid.parse().ok()?,
                handle: handle.parse().ok()?,
                path: (*path).into(),
            },
            ["kill", pid, started, name, path] => Request::Kill {
                pid: pid.parse().ok()?,
                started: started.parse().ok()?,
                name: (*name).into(),
                path: (*path).into(),
            },
            ["disable", id] => Request::Disable((*id).into()),
            ["enable", id] => Request::Enable((*id).into()),
            _ => return None,
        };
        Some(((*nonce).to_owned(), request))
    }
}

/// Tylko urządzenia USB, nigdy koncentrator główny. Bez znaków, których nie ma w ID z PnP.
pub fn is_usb_device_id(instance_id: &str) -> bool {
    let upper = instance_id.to_ascii_uppercase();
    upper.starts_with("USB\\")
        && !upper.contains("ROOT_HUB")
        && upper.len() <= 200
        && !upper.chars().any(|c| c.is_control() || c == '"')
}

/// Numer portu z `CM_DRP_LOCATION_INFORMATION`, np. `Port_#0004.Hub_#0002`.
pub fn port_from_location(location: &str) -> Option<u32> {
    let rest = location.split("Port_#").nth(1)?;
    let digits: String = rest.chars().take_while(char::is_ascii_digit).collect();
    digits.parse().ok().filter(|port| *port > 0)
}

fn xml_escape(text: &str) -> String {
    text.replace('&', "&amp;")
        .replace('<', "&lt;")
        .replace('>', "&gt;")
        .replace('"', "&quot;")
}

/// Definicja zadania: uruchamiane tylko na żądanie, z najwyższymi uprawnieniami, także na
/// baterii (domyślne `schtasks /Create` bez XML blokuje start na laptopie bez zasilacza).
pub fn task_xml(user: &str, command: &str) -> String {
    let (user, command) = (xml_escape(user), xml_escape(command));
    format!(
        r#"<?xml version="1.0" encoding="UTF-16"?>
<Task version="1.2" xmlns="http://schemas.microsoft.com/windows/2004/02/mit/task">
  <RegistrationInfo>
    <Description>Ejectra: obsługa urządzeń USB bez pytania o zgodę</Description>
  </RegistrationInfo>
  <Triggers />
  <Principals>
    <Principal id="Author">
      <UserId>{user}</UserId>
      <LogonType>InteractiveToken</LogonType>
      <RunLevel>HighestAvailable</RunLevel>
    </Principal>
  </Principals>
  <Settings>
    <MultipleInstancesPolicy>Queue</MultipleInstancesPolicy>
    <DisallowStartIfOnBatteries>false</DisallowStartIfOnBatteries>
    <StopIfGoingOnBatteries>false</StopIfGoingOnBatteries>
    <AllowStartOnDemand>true</AllowStartOnDemand>
    <Enabled>true</Enabled>
    <ExecutionTimeLimit>PT2M</ExecutionTimeLimit>
  </Settings>
  <Actions Context="Author">
    <Exec>
      <Command>{command}</Command>
      <Arguments>--return-request</Arguments>
    </Exec>
  </Actions>
</Task>
"#
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn cycle_port_ioctl_matches_usbiodef_h() {
        assert_eq!(IOCTL_USB_HUB_CYCLE_PORT, (0x22 << 16) | (273 << 2));
    }

    #[test]
    fn only_usb_devices_can_be_restored() {
        assert!(is_usb_device_id(
            r"USB\VID_1058&PID_2626\5758383244393552594C5A35"
        ));
        assert!(!is_usb_device_id(r"USB\ROOT_HUB30\4&1"));
        assert!(!is_usb_device_id(r"SCSI\DISK&VEN_NVME"));
        assert!(!is_usb_device_id("USB\\A\" --disable"));
    }

    #[test]
    fn reads_port_number_from_location() {
        assert_eq!(port_from_location("Port_#0004.Hub_#0002"), Some(4));
        assert_eq!(port_from_location("Port_#0000.Hub_#0002"), None);
        assert_eq!(port_from_location("PCI bus 0"), None);
    }

    #[test]
    fn task_runs_elevated_on_demand_also_on_battery() {
        let xml = task_xml(r"PC\Jan & Ola", r"C:\Program Files\Ejectra\x.exe");
        assert!(xml.contains("<RunLevel>HighestAvailable</RunLevel>"));
        assert!(xml.contains("<DisallowStartIfOnBatteries>false"));
        assert!(xml.contains("Jan &amp; Ola"));
        assert!(xml.contains("<Arguments>--return-request</Arguments>"));
    }

    #[test]
    fn requests_survive_the_round_trip() {
        let all = [
            Request::Return(r"USB\VID_1&PID_2\3".into()),
            Request::Eject {
                device: r"SCSI\DISK&VEN_WD\1".into(),
                force: true,
                power_off: false,
                close_windows: true,
                kill_programs: false,
            },
            Request::CloseFile {
                pid: 7,
                handle: 1234,
                path: r"E:\a b.txt".into(),
            },
            Request::Kill {
                pid: 7,
                started: 99,
                name: "a.exe".into(),
                path: r"E:\a.exe".into(),
            },
            Request::Disable("USB\\A".into()),
            Request::Enable("USB\\A".into()),
        ];
        for request in all {
            let text = request.encode("n1").unwrap();
            assert_eq!(Request::decode(&text), Some(("n1".into(), request)));
        }
    }

    #[test]
    fn request_fields_cannot_smuggle_lines() {
        assert!(Request::Return("USB\\A\ndisable".into())
            .encode("n")
            .is_none());
        assert!(Request::decode("n\nformat\nC:").is_none());
        assert!(Request::decode("").is_none());
    }

    #[test]
    fn system_processes_and_ejectra_are_protected() {
        assert!(is_protected_process("Explorer.EXE"));
        assert!(is_protected_process("ejectra.exe"));
        assert!(!is_protected_process("notepad.exe"));
    }
}
