//! „Przypomnienie o zapomnianym urządzeniu” (jak w USB Safely Remove) — czysta logika.

use crate::device::Device;

/// O czym przypomnieć przy zamykaniu Windows: podłączone pendrive'y i karty oraz wszystko,
/// co odłączono, ale nadal tkwi w porcie. Podłączone na stałe dyski USB pomijamy.
pub fn forgotten<'a>(connected: &'a [Device], stopped: &'a [Device]) -> Vec<&'a Device> {
    connected
        .iter()
        .filter(|d| d.removable && d.media_present)
        .chain(stopped)
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::{DeviceProvider, MockProvider};

    #[test]
    fn reminds_about_pendrives_and_ejected_devices_but_not_fixed_disks() {
        let all = MockProvider::new().discover().unwrap();
        let names: Vec<_> = forgotten(&all, &[]).iter().map(|d| d.id.clone()).collect();
        assert_eq!(names.len(), 2, "pendrive i karta, bez dysku WD");
        assert_eq!(forgotten(&[], &all[2..]).len(), 1);
        assert!(forgotten(&all[2..], &[]).is_empty());
    }
}
