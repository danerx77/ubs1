# AGENTS.md — instrukcje dla agentów AI i programistów

Przeczytaj ten plik w całości przed pierwszą zmianą. Zawiera mapę kodu, więc nie trzeba
przeszukiwać całego repozytorium.

## 0. Zasady trwałe właściciela (pamiętaj zawsze)

1. **Trzymaj układ struktury plików.** Wszystko, co należy do projektu, leży w `ejectra/`.
   Nic obok `ejectra/` (żadnego `src/`, `package.json`, konfiguracji innych frameworków).
2. **Nie buduj od nowa.** Poprawiaj i rozwijaj istniejący kod. Nie zmieniaj technologii UI.
3. **Trzymaj wygląd** opisany w punkcie 2.
4. **Gotowe programy trafiają obok `build.bat`**, nie do `dist/`.
5. Nowe pliki `.md` idą do `docs/`. W głównym folderze zostają tylko `README.md` i `AGENTS.md`.
6. Po zmianie struktury, funkcji albo przepływu zaktualizuj ten plik (punkty 3–5).
7. Odpowiadaj właścicielowi po polsku, prostym językiem.

## 1. Układ plików

```text
ejectra/                        ← główny folder; WSZYSTKO jest w środku
├─ build.bat                    buduje i kładzie ejectra.exe + ejectra-cli.exe TUTAJ
├─ README.md                    instrukcja dla użytkownika
├─ AGENTS.md                    ten plik
├─ Cargo.toml  Cargo.lock       workspace
├─ .gitignore  .gitattributes   (.bat i .ps1 muszą mieć CRLF)
├─ .github/workflows/ci.yml
├─ apps/ejectra/                program okienkowy → ejectra.exe
│  ├─ Cargo.toml                wersja programu, funkcje windows-sys
│  ├─ build.rs                  osadza ejectra.ico i manifest (DPI, nowe kontrolki)
│  ├─ ejectra.ico               ikona exe / okna / zasobnika
│  └─ src/
│     ├─ main.rs                tylko start
│     └─ gui/ mod.rs view.rs menu.rs dialogs.rs util.rs
├─ crates/
│  ├─ ejectra-core/             logika bez Windows (testy działają wszędzie)
│  ├─ ejectra-windows/          Win32: lib.rs (fasada) + platform.rs (całe FFI)
│  └─ ejectra-cli/              → ejectra-cli.exe
├─ docs/                        funkcje, struktura, porównania, plan, podpisywanie
└─ scripts/                     build-release.ps1, sign.ps1, generate_icon.py
```

Uwaga: GitHub Actions czyta `.github/` tylko z korzenia repozytorium. Jeśli `ejectra/` jest
podfolderem, CI nie wystartuje — nie przenoś go bez zgody właściciela.

## 2. Wygląd (nie zmieniać bez prośby)

- Okno: nagłówek (ikona, „Ejectra”, liczniki) → rząd przycisków (po lewej akcje, po prawej
  „Odśwież” i „Opcje”) → karty urządzeń → jedna linia podpowiedzi.
- Karta: ikona, pogrubiona nazwa, szczegóły, pasek zajętości, po prawej stan i wolne miejsce.
  Wysokość 88 px (96 DPI), zaokrąglone rogi.
- Kolory tylko z palet `LIGHT` / `DARK` w `gui/view.rs`. Motyw domyślnie za Windows.
- „Odłącz” to jedyny niebieski przycisk.
- **Zasobnik:** lewy klik i dwuklik → okno przy zegarze (`show_near_tray`);
  prawy klik i `Ctrl+Alt+E` → menu z urządzeniami (jedno kliknięcie odłącza) i poleceniami.
  Opcja „Lewy klik ikony otwiera menu zamiast okna” (`tray_click_opens_menu`).
- `Esc` i X chowają okno do zasobnika.
- Ikona programu: niebieski kafel, biały trójkąt „wysuń”, miętowa belka.
  Zmieniasz ją w `scripts/generate_icon.py`, potem `python scripts/generate_icon.py`.
- Natywny Win32 (`windows-sys`). Bez egui i webview. Napisy po polsku.

## 3. Mapa kodu: gdzie co poprawiać

| Chcę zmienić… | Plik → funkcja |
|---|---|
| **Nie widać dysku** | `platform.rs` → `discover`, `enumerate_disks`, `volume_disk_number`, `volume_bus_type`; `lib.rs` → `DISK_GUID`, `is_hotplug_bus` |
| Nazwa / rodzaj urządzenia | `platform.rs` → `device_display_name`, `classify_device`, `parse_storage_descriptor` |
| Odłączanie | `platform.rs` → `eject`, `eject_via_pnp`, `eject_media`, `usb_parent` |
| Zatrzymanie dysku | `platform.rs` → `stop_and_eject`, `scsi_stop_unit` |
| Przywracanie | `platform.rs` → `restart_device`, `return_device` |
| Wyłączanie na stałe | `platform.rs` → `disable_usb`, `enable_usb`, `usb_only` |
| „Co blokuje” | `platform.rs` → `locks`, `processes_on_drives`, `working_directory`, `restart_manager_locks` |
| Diagnostyka | `platform.rs` → `diagnostics_report` |
| Kliknięcia ikony, okno | `gui/mod.rs` → `window_proc` (`WM_TRAY`), `show_near_tray`, `run` |
| Menu zasobnika | `gui/mod.rs` → `stop_menu`, `track`, `device_submenu`; rysowanie `gui/menu.rs` |
| Menu karty / „Więcej…” | `gui/mod.rs` → `context_menu`, `run_command` (stałe `CMD_*`) |
| Przyciski | `gui/mod.rs` → `BUTTONS`, `update_buttons` |
| Treść kart | `gui/mod.rs` → `card`, `refresh_view` |
| Wygląd, kolory, pusty stan | `gui/view.rs` |
| Opcje | `gui/dialogs.rs` → `options` + `ejectra-core/src/config.rs` |
| Ikona/skrót urządzenia | `gui/dialogs.rs` → `device_settings`; `gui/mod.rs` → `register_hotkeys` |
| Reguły autorun | `gui/dialogs.rs` → `autorun_rules`; `ejectra-core/src/autorun.rs` |
| Powiadomienia, podłączenie/wyjęcie | `gui/mod.rs` → `handle_events`, `balloon` |
| Operacje z UAC | `gui/mod.rs` → `run_elevated`, `helper` |
| CLI | `crates/ejectra-cli/src/main.rs` |

### Przepływ

```text
GUI (gui/mod.rs) ──spawn──► wątek roboczy ──► trait DeviceProvider (core/provider.rs)
       ▲                                        ├─ WindowsProvider (platform.rs)
       └──── Event + WM_EVENT ◄─────────────────┴─ MockProvider (--demo, Linux)
```

## 4. Wykrywanie i ściąga diagnostyczna

`discover()` robi po kolei:

1. litery A–Z typu wymienny(2) lub stały(3) → numer dysku, etykieta, pojemność;
2. `enumerate_disks()` → SetupAPI po `GUID_DEVINTERFACE_DISK`, dysk systemowy pomijany;
3. hot-plug = rodzic USB **lub** magistrala 4/7/12/13 **lub** nośnik wymienny **lub** polityka usuwania;
4. siatka bezpieczeństwa: litery, których SetupAPI nie zwróciło, a są wymienne albo na magistrali
   USB/FireWire/SD.

Użytkownik przysyła „Diagnostykę wykrywania” (prawy klik ikony):

| Objaw w raporcie | Znaczenie | Gdzie szukać |
|---|---|---|
| „Dyski fizyczne” puste | SetupAPI nic nie zwróciło — **zawsze błąd programu** | `DISK_GUID`, struktury `Sp*`, `enumerate_disks` |
| `dysk=None` przy literze | nie udało się odczytać numeru | `volume_disk_number` |
| `magistrala=7`, brak na liście | dysk USB odfiltrowany | warunek `hotplug`, `system_disk` |
| `magistrala=11/17` | SATA/NVMe — wewnętrzny, ukryty celowo | opcja „Pokazuj wszystkie dyski” |
| Jest węzeł USB, brak dysku, `kodProblemu=47` | odłączony, czeka na wyjęcie | „Przywróć” |
| `kodProblemu=22` | wyłączony | „Przywróć” / `enable_usb` |

### Historia błędów (nie powtórzyć)

- **0.4.0:** `GUID_DEVINTERFACE_DISK` kończył się na `…FB8F` zamiast `…FB8B`. Program nie widział
  żadnego dysku, choć węzeł USB był zdrowy. Pilnuje tego test w `ejectra-windows/src/lib.rs`.
  Wniosek: każdą stałą Win32 sprawdzaj z dokumentacją Microsoft.
- **0.4.0:** w repozytorium brakowało `ejectra.ico`, więc exe nie miał ikony.
- Wysuwać trzeba **rodzica USB**, nie węzeł `USBSTOR\DISK`.
- Dyski USB HDD/SSD mają typ napędu „stały”, nie „wymienny”.

## 5. Budowanie i testy

```powershell
build.bat                 # Windows: zainstaluje brakujące narzędzia i zbuduje exe
build.bat test            # najpierw testy
cargo test --workspace
ejectra.exe --demo        # interfejs bez ruszania prawdziwych dysków
```

Linux (bez Windows):

```bash
cargo test -p ejectra-core -p ejectra-windows -p ejectra-cli
rustup target add x86_64-pc-windows-gnu
cargo check --workspace --target x86_64-pc-windows-gnu   # OBOWIĄZKOWO po zmianach w platform.rs i gui/
cargo build --release --target x86_64-pc-windows-gnu     # wymaga MinGW-w64
```

Wine pokazuje interfejs, ale **nie** rejestruje interfejsów dysków ani węzłów USB. Wykrywanie
i odłączanie trzeba sprawdzić na prawdziwym Windows z testowym pendrivem.

## 6. Zasady bezpieczeństwa (nienegocjowalne)

1. Sukces odłączenia tylko po `CR_SUCCESS` albo udanym `IOCTL_STORAGE_EJECT_MEDIA`.
   Weto pokazujemy użytkownikowi.
2. Nigdy nie zamykamy cudzych uchwytów siłą. Wolno: `WM_CLOSE`, a zakończenie procesu
   tylko po potwierdzeniu i porównaniu czasu startu (ochrona przed ponownym użyciem PID).
3. Nie kończymy automatycznie procesów systemowych, usług ani procesów innej sesji.
4. Przed operacją odświeżamy listę i dopasowujemy po identyfikatorze PnP.
5. Dysk systemowy nigdy nie trafia na listę; wyłączać wolno tylko węzły `USB\…`.
6. Bez sterowników `.sys`, bez telemetrii, bez wysyłania danych.

## 7. Konwencje

- Rust 2021, wersja minimalna w `Cargo.toml`. `cargo fmt --all` przed zapisem do repo.
- FFI ręcznie w `platform.rs`, z komentarzem o DLL. Czystą logikę testuj.
- Nowa funkcja systemowa: metoda traitu w core → Windows → mock → test.
- GUI nie trzyma pożyczki `APP` podczas menu i okienek (procedura okna jest wielowejściowa).
- Nie zmieniaj nazw exe ani formatu `config.toml` bez zgodności wstecz
  (nowe pola zawsze z `#[serde(default)]`).
- Wersję podnoś we wszystkich czterech `Cargo.toml` (diagnostyka ją pokazuje).
