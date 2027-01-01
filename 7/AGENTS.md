# AGENTS.md — instrukcje dla agentów AI i programistów

Przeczytaj ten plik w całości przed pierwszą zmianą. Zawiera mapę kodu, więc nie trzeba
przeszukiwać całego repozytorium.

## 0. Zasady trwałe właściciela (pamiętaj zawsze)

1. **Po KAŻDEJ poprawce zaktualizuj `AGENTS.md` i `docs/porownania.md`** (porównanie).
   `AGENTS.md`: mapa kodu, historia błędów. `porownania.md`: sekcja „Stan obecny” i „Historia zmian”.
   Zadanie bez tych dwóch aktualizacji nie jest skończone.
2. **Projekt leży w głównym folderze** (tam, gdzie `Cargo.toml` i `build.bat`), nie w podfolderze
   typu `ejectra/`.
3. **Nie buduj od nowa.** Poprawiaj i rozwijaj istniejący kod. Nie zmieniaj technologii UI.
4. **Trzymaj wygląd** opisany w punkcie 2.
5. **Gotowe programy (exe, zip, sumy) trafiają do `dist\`**, nie do głównego folderu.
6. **Wersja:** obecnie `0.1.4`. Właściciel potwierdził, że **odłączanie działa** (dysk staje),
   a **przywracanie działa dla pendrive’ów**. Zostajemy przy `0.1.x`, dopóki nie potwierdzi
   przywracania dysków USB SATA.
7. Nowe pliki `.md` idą do `docs/`. W głównym folderze zostają tylko `README.md` i `AGENTS.md`.
8. Odpowiadaj właścicielowi po polsku, prostym językiem.
9. **„Przywróć” nie może za każdym razem pokazywać pytania UAC** (prośba właściciela).
   Nie psuj odłączania, które działa.

## 1. Układ plików

```text
./                              ← główny folder projektu
├─ build.bat                    buduje do dist\
├─ dist/                        ejectra.exe, ejectra-cli.exe, ZIP (nie trafia do repo)
├─ README.md  AGENTS.md
├─ Cargo.toml  Cargo.lock       workspace
├─ .gitignore  .gitattributes   (.bat i .ps1 muszą mieć CRLF)
├─ .github/workflows/ci.yml
├─ apps/ejectra/                program okienkowy → ejectra.exe
│  ├─ build.rs                  osadza ikony (numery 1–4) i manifest
│  ├─ ejectra.ico  icons/       ikona programu i ikony urządzeń (generowane)
│  └─ src/gui/                  mod.rs view.rs menu.rs dialogs.rs util.rs
├─ crates/
│  ├─ ejectra-core/             logika bez Windows (testy działają wszędzie)
│  ├─ ejectra-windows/          Win32: lib.rs (fasada) + platform.rs (całe FFI)
│  └─ ejectra-cli/              → ejectra-cli.exe
├─ docs/                        funkcje, struktura, porównania, plan, podpisywanie
└─ scripts/                     build-release.ps1, sign.ps1, generate_icon.py
```

Pliki `index.html`, `package.json`, `package-lock.json`, `tsconfig.json`, `vite.config.ts` i `src/`
to tylko strona-podgląd wymagana przez narzędzie, w którym projekt był edytowany. Program ich
nie używa i `build.bat` ich nie czyta. Kod programu jest w `apps/` i `crates/`.

## 2. Wygląd (nie zmieniać bez prośby)

- Okno: nagłówek (ikona, „Ejectra”, liczniki) → rząd przycisków (po lewej akcje, po prawej
  „Odśwież” i „Opcje”) → karty urządzeń → jedna linia podpowiedzi.
- Karta: ikona, pogrubiona nazwa, szczegóły, pasek zajętości, po prawej stan i wolne miejsce.
  Wysokość 88 px (96 DPI), zaokrąglone rogi.
- Kolory tylko z palet `LIGHT` / `DARK` w `gui/view.rs`. Motyw domyślnie za Windows.
- „Odłącz” to jedyny niebieski przycisk.
- **Zasobnik:** lewy klik → małe okienko przy zegarze (`gui/flyout.rs`, wzór: Zentimo);
  dwuklik albo zębatka w okienku → główne okno (`show_near_tray`). Lewy klik NIE otwiera
  głównego okna (prośba właściciela). Prawy klik i `Ctrl+Alt+E` → menu z urządzeniami (jedno kliknięcie odłącza) i poleceniami.
  Opcja „Lewy klik ikony otwiera menu zamiast okienka” (`tray_click_opens_menu`).
- `Esc` i X chowają okno do zasobnika.
- Ikona programu: **sam pendrive**, ukośnie, bez kafla i bez zielonego kółka (prośba właściciela).
  Urządzenia: pendrive (niebieski), dysk (grafitowy z talerzem), karta (pomarańczowa).
  Wszystkie rysuje `python scripts/generate_icon.py`.
- Natywny Win32 (`windows-sys`). Bez egui i webview. Napisy po polsku.

## 3. Mapa kodu: gdzie co poprawiać

| Chcę zmienić… | Plik → funkcja |
|---|---|
| **Nie widać dysku** | `platform.rs` → `discover`, `enumerate_disks`, `volume_disk_number`, `volume_bus_type`; `lib.rs` → `DISK_GUID`, `is_hotplug_bus` |
| Nazwa / rodzaj urządzenia | `platform.rs` → `device_display_name`, `classify_device`, `parse_storage_descriptor` |
| Odłączanie | `platform.rs` → `eject`, `eject_via_pnp`, `release_volumes`, `eject_media`, `usb_parent` |
| Wymuszone odłączanie | `platform.rs` → `force_eject`; GUI `CMD_FORCE`, `dialogs::confirm_force`; CLI `--force` |
| Okienko „Nie można odłączyć” | `gui/dialogs.rs` → `blocked`; `gui/mod.rs` → `apply_choice` |
| Ikony urządzeń i programu | `scripts/generate_icon.py`, `apps/ejectra/build.rs`, `gui/util.rs` → `device_icon` |
| Zatrzymanie dysku | `platform.rs` → `stop_and_eject`, `scsi_stop_unit` |
| Przywracanie | `platform/restore.rs` → `restart_device`, `cycle_port`, `silent_return`; `platform.rs` → `return_device`; GUI `give_back`, `setup_and_give_back` |
| Przywracanie bez UAC (zadanie) | `platform/restore.rs` → `install_silent_return`, `run_return_request`; `restore_logic.rs` → `task_xml`, `HELPER_EXE` |
| Odłączanie dysku USB „do przywrócenia” | `platform.rs` → `is_restorable_disk`, `detach`, `remove_for_return` |
| Zlecenia dla pomocnika bez UAC | `restore_logic.rs` → `Request`; `restore.rs` → `run_task`, `execute`; GUI `privileged` |
| Zamknięcie pojedynczego pliku | `platform.rs` → `close_handle`, `scan_handles`; `dialogs::blocked` („Zamknij plik”) |
| Kończenie programów z dysku | `platform.rs` → `kill_programs_on`, `may_touch`; `restore_logic.rs` → `is_protected_process` |
| Przypomnienia | `core/reminder.rs`; `gui/mod.rs` → `remind_forgotten`, `shutdown_reason`, `WM_QUERYENDSESSION` |
| Wyłączanie na stałe | `platform.rs` → `disable_usb`, `enable_usb`, `usb_only` |
| „Co blokuje” | `platform.rs` → `quick_locks` (szybkie), `locks` (pełne, w tle), `processes_on_drives`, `working_directory`, `restart_manager_locks` |
| Diagnostyka | `platform.rs` → `diagnostics_report` |
| Małe okienko przy zegarze | `gui/flyout.rs` (rysowanie, mysz, klawiatura); `gui/mod.rs` → `update_flyout`, `flyout_action` |
| Zamykanie okien z dysku | `platform.rs` → `ask_programs_to_leave`, `closable_users`; opcja `close_windows_on_eject` |
| Kto ma otwarty plik/folder | `platform.rs` → `handle_holders`, `scan_handles` (limit 3 s) |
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
| sekcja „Przywracanie”: `port=None` lub „brak interfejsu” | nie da się zresetować portu | `port_number`, `hub_path` |
| `zadanieBezPytań=false` | „Przywróć” najpierw zapyta o jednorazową zgodę | `silent_return_installed` |
| `kodProblemu=22` | wyłączony | „Przywróć” / `enable_usb` |

### Historia błędów (nie powtórzyć)

- **0.1.2 — „Przywróć” nie działało:** węzła z kodem 47 **nie da się ożywić przez disable/enable
  jego samego** (uwe-sieber.de, RestartSrDev). Trzeba zresetować port koncentratora
  (`IOCTL_USB_HUB_CYCLE_PORT` = 0x220444, administrator). Sukces = węzeł uruchomiony bez problemu,
  a nie `CR_SUCCESS` z `CM_Enable_DevNode`.
- **0.1.2 — błąd był połykany:** `elevate_return` robił `.map(|_| ())` na kodzie wyjścia pomocnika.
- **0.1.2 — UAC przy każdym kliknięciu.** Teraz: jednorazowa zgoda → zadanie „Ejectra Przywracanie”
  uruchamia `%ProgramFiles%\Ejectra\ejectra-przywroc-2.exe --return-request`.
  Bezpieczeństwo: exe tylko w Program Files; żądanie (`%LOCALAPPDATA%\Ejectra\przywroc.txt`) przyjmuje
  wyłącznie czynności z `Request` (od 0.1.4) na urządzeniach USB / dyskach zewnętrznych; pomocnik nie czyta ustawień i nie pisze w folderze użytkownika.
  Po zmianie logiki pomocnika (także odłączania) **podnieś numer w `HELPER_EXE`** i dopisz stary do
  `OLD_HELPERS`. Plik zlecenia może nadpisać każdy program użytkownika — każde pole sprawdzaj w `execute`.
  Ograniczenie: konto bez praw administratora (zgodę daje inne konto) nie skorzysta z trybu bez pytań.

- **0.1.4 — dysk USB SATA nie wracał (WD 1058:2626, koncentrator `VIA_ROOT_HUB`, kod 47):**
  sterownik VIA odrzuca `CYCLE_PORT` (błąd 1), a koncentratora nie restartowaliśmy, bo były na nim
  inne urządzenia (mysz itp.). Teraz: (1) z uprawnieniami dysk „stały” odłączamy przez
  `CM_Query_And_Remove_SubTree` (kod 21), który cofa zwykłe „uruchom ponownie”
  (`DIF_PROPERTYCHANGE`) bez resetu portu; (2) dla kodu 47 restartujemy koncentrator, jeśli nie
  pracuje na nim inna **pamięć masowa**. Skutek uboczny: mysz/klawiatura mrugną, a inne dyski
  z tego koncentratora odłączone wcześniej też mogą wrócić. Pendrive’y idą starą drogą.
  **Nie sprawdzone na sprzęcie.**
- **0.4.0:** `GUID_DEVINTERFACE_DISK` kończył się na `…FB8F` zamiast `…FB8B`. Program nie widział
  żadnego dysku, choć węzeł USB był zdrowy. Pilnuje tego test w `ejectra-windows/src/lib.rs`.
  Wniosek: każdą stałą Win32 sprawdzaj z dokumentacją Microsoft.
- **0.4.0:** w repozytorium brakowało `ejectra.ico`, więc exe nie miał ikony.
- **0.1.1 — brak ikony w oknie:** `app_icon` ładował zasób nr 2 (`ptr::dangling::<u16>()` to
  adres 2), a ikona ma numer 1. Numery zasobów zapisuj jawnie.
- **0.1.1 — „program nie odpowiada” po „Odłącz”:** karta nie pokazywała „Odłączanie…”, po wecie
  Restart Manager dostawał do 3000 plików, a przyciski okienka pracowały w wątku interfejsu.
  Wniosek: nic wolnego w wątku okna; po wecie tylko `quick_locks`, pełne sprawdzenie w tle.
- **0.1.1 — nie dało się odłączyć (PNP_VetoDevice):** brakowało wymuszonego odłączenia.
- **0.1.2 — błąd Win32 158 „demontaż wolumenu”, nic się nie odłączało:** zamienione stałe.
  Prawidłowo: `FSCTL_LOCK_VOLUME`=0x90018, `UNLOCK`=0x9001C, `DISMOUNT`=0x90020. Test sprawdzał
  tę samą błędną wartość — testy stałych licz z numeru funkcji w winioctl.h, nie z kodu.
- **0.1.2 — WinRust blokował dysk:** otwarty folder/uchwyt. Przed odłączeniem wysyłamy oknom
  takich programów `WM_DEVICECHANGE`/`DBT_DEVICEREMOVECOMPLETE` z `DBTF_MEDIA` (WinRust zamyka
  wtedy karty, `navigate/ejected.rs`), potem `WM_CLOSE`. Nigdy do `explorer.exe`.
- Dioda pendrive’a: Windows nie odcina zasilania portu. Dla nośnika wymiennego wysyłamy
  `IOCTL_STORAGE_EJECT_MEDIA` (po udanej blokadzie; przy wecie `LOAD_MEDIA`). Nie każdy gaśnie.
- Wysuwać trzeba **rodzica USB**, nie węzeł `USBSTOR\DISK`.
- Dyski USB HDD/SSD mają typ napędu „stały”, nie „wymienny”.

## 5. Budowanie i testy

```powershell
build.bat                 # Windows: zainstaluje brakujące narzędzia i zbuduje do dist\
build.bat test            # najpierw testy
cargo test --workspace
dist\ejectra.exe --demo   # interfejs bez ruszania prawdziwych dysków
```

Linux (bez Windows):

```bash
cargo test -p ejectra-core -p ejectra-windows -p ejectra-cli
rustup target add x86_64-pc-windows-gnu
cargo check --workspace --target x86_64-pc-windows-gnu   # OBOWIĄZKOWO po zmianach w platform.rs i gui/
cargo build --release --target x86_64-pc-windows-gnu     # wymaga MinGW-w64
```

Starsze Wine (8.x) nie ma `bcryptprimitives.dll` — do testu połóż obok exe zaślepkę z `ProcessPrng`.
Wine pokazuje interfejs, ale **nie** rejestruje interfejsów dysków ani węzłów USB. Wykrywanie
i odłączanie trzeba sprawdzić na prawdziwym Windows z testowym pendrivem.

Do sprawdzenia na prawdziwym sprzęcie (0.1.4): dysk USB SATA: włącz „bez pytań UAC” → odłącz
(talerz staje) → „Przywróć”; „Zamknij plik”; program z pendrive’a kończony przy odłączaniu;
przypomnienie po 3 min i przy zamykaniu Windows. Oraz z 0.1.3: odłącz → „Przywróć” → zgoda (raz) → litera wraca;
drugi raz bez żadnego okna; po restarcie komputera też; dwa dyski — wraca tylko wybrany.

## 6. Zasady bezpieczeństwa (nienegocjowalne)

1. Sukces odłączenia tylko po `CR_SUCCESS` albo udanym `IOCTL_STORAGE_EJECT_MEDIA`.
   Weto pokazujemy użytkownikowi.
2. Bez zgody użytkownika niczego nie zamykamy siłą. Wolno: powiadomienie o wyjętym nośniku i `WM_CLOSE`
   (także automatycznie, opcja `close_windows_on_eject`). **Wyjątek na prośbę właściciela (0.1.4):**
   programy uruchomione z dysku zewnętrznego kończymy bez pytania (`kill_programs_on_eject`, domyślnie
   włączone, da się wyłączyć w Opcjach). Zamknięcie pojedynczego pliku, „Zakończ proces” i wymuszone
   odłączenie **tylko po potwierdzeniu** (domyślnie „Nie”), a przy procesie po porównaniu czasu startu.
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
