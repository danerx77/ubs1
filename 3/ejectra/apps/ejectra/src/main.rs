//! Ejectra — bezpieczne odłączanie urządzeń USB (menu w zasobniku jak w USB Safely Remove).
//!
//! Argumenty: `--tray` (start schowany), `--demo` (przykładowe urządzenia, nic nie rusza
//! prawdziwych dysków), `--return <instance id>` (pomocnik uruchamiany jako administrator).

#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

#[cfg(windows)]
mod gui;

#[cfg(windows)]
fn main() {
    gui::run();
}

#[cfg(not(windows))]
fn main() {
    eprintln!("Ejectra działa tylko w Windows. Na tym systemie dostępne jest CLI (ejectra-cli).");
}
