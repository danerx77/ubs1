//! Czysta logika przywracania (bez Win32) — testy działają na każdym systemie.

#![cfg_attr(not(windows), allow(dead_code))]

/// usbiodef.h: `USB_HUB_CYCLE_PORT` = 273, `USB_CTL(id)` =
/// `CTL_CODE(FILE_DEVICE_USB = 0x22, id, METHOD_BUFFERED, FILE_ANY_ACCESS)`.
pub const IOCTL_USB_HUB_CYCLE_PORT: u32 = 0x0022_0444;

/// Nazwa zadania w Harmonogramie zadań.
pub const TASK_NAME: &str = "Ejectra Przywracanie";

/// Kopia programu w `Program Files` uruchamiana przez zadanie. Numer rośnie, gdy zmienia się
/// logika przywracania (wtedy program sam poprosi o ponowne włączenie).
pub const HELPER_EXE: &str = "ejectra-przywroc-1.exe";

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
    <Description>Ejectra: przywracanie odłączonych urządzeń USB bez pytania o zgodę</Description>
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
}
