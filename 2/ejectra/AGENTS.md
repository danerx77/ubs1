# AGENTS.md — instrukcje dla agentów AI i deweloperów pracujących nad Ejectrą

> Plik nazywa się wyłącznie `AGENTS.md` (kanoniczna nazwa konwencji agentów).
> Kopia różniąca się tylko wielkością liter została celowo usunięta —
> na Windows takie nazwy kolidują w systemie plików i potrafią zepsuć klona `git`.

## Misja

Ejectra to ultra-nowoczesny, napisany w Rust odpowiednik **USB Safely Remove**:
szybkie i bezpieczne odłączanie urządzeń przenośnych (USB, SATA hot-plug, FireWire)
w Windows — z menu przy zasobniku, gorącym klawiszem, inspekcją blokad, przywracaniem
urządzeń i regułami autorun. Kod źródłowy: workspace Cargo (`crates/*`, `apps/ejectra`).
Dokumentacja projektowa (PL): `docs/struktura.md`, `docs/porownania.md`, `docs/plan-dzialania.md`, `docs/podpisywanie.md`.

## Wygląd i struktura plików — zasady trwałe (nie zmieniać bez prośby właściciela)

**Właściciel projektu wymaga, żeby program zachował obecny wygląd i układ plików.**
Rozwijamy i poprawiamy to, co jest. Nie budujemy od nowa i nie podmieniamy technologii UI.

### Układ plików

```text
ejectra/                  ← główny folder; wszystko jest w środku
├─ build.bat              ← buduje i kładzie ejectra.exe + ejectra-cli.exe TUTAJ
├─ README.md  AGENTS.md  Cargo.toml  Cargo.lock
├─ apps/ejectra/          ← program okienkowy (src/gui: mod, view, menu, dialogs, util)
├─ crates/                ← ejectra-core, ejectra-windows, ejectra-cli
├─ docs/                  ← cała pozostała dokumentacja
└─ scripts/               ← wydanie, podpisywanie, ikona
```

- Nie twórz folderów ani plików projektu poza `ejectra/`.
- Nie dodawaj w głównym folderze nowych plików `.md` — idą do `docs/`.
- Gotowe programy trafiają obok `build.bat`, nie do `dist/`.

### Wygląd

- Okno: nagłówek (ikona, „Ejectra”, liczniki) → rząd przycisków (po lewej akcje, po prawej
  „Odśwież” i „Opcje”) → karty urządzeń → jedna linia podpowiedzi na dole.
- Karta: ikona, pogrubiona nazwa, linia szczegółów, pasek zajętości, po prawej kolorowy stan
  i wolne miejsce. Wysokość 88 px (przy 96 DPI), zaokrąglone rogi.
- Kolory wyłącznie z palet `LIGHT` / `DARK` w `gui/view.rs`. Motyw domyślnie za Windows.
- „Odłącz” jest jedynym wyróżnionym (niebieskim) przyciskiem.
- Menu zasobnika: duże pozycje z ikoną, nazwą i opisem; jedno kliknięcie odłącza.
- Czcionka systemowa (Segoe UI), skalowanie przez `util::scale`. Napisy po polsku.
- Natywny Win32 (`windows-sys`). Nie wracać do egui, nie dodawać webview.
- Po zmianie interfejsu uruchom `ejectra.exe --demo` i obejrzyj oba motywy.

## Złote zasady bezpieczeństwa (nienegocjowalne)

1. **Nigdy nie zgłaszaj fałszywego sukcesu.** Sukces odłączenia zgłaszamy tylko po
   `CR_SUCCESS` z `CM_Request_Device_EjectW` (albo udanym `IOCTL_STORAGE_EJECT_MEDIA`).
   Weto (`CR_REMOVE_VETOED`) to wynik do pokazania użytkownikowi, nie błąd do ukrycia.
2. **Nigdy nie zamykaj cudzych uchwytów plików siłą** (Windows nie ma bezpiecznej operacji
   „zwolnij ten jeden plik” w obcym procesie). Dozwolone: `WM_CLOSE` (delikatnie, aplikacja może
   zapytać o zapis) oraz — wyłącznie po potwierdzeniu użytkownika — zakończenie procesu.
3. **Koniec procesu tylko z weryfikacją tożsamości PID.** Przed `TerminateProcess` porównaj
   czas startu procesu (`GetProcessTimes`) z czasem znanym z inspekcji blokad. Brak czasu startu
   = odmowa. Brama `confirmed` w traitcie `DeviceProvider::terminate_owner` jest obowiązkowa.
4. **Procesy chronione, usługi i krytyczne elementy Windows** (explorer.exe, csrss, winlogon,
   procesy w innej sesji) nigdy nie są kończone automatycznie.
5. **Rewaliduj przed operacją.** Tuż przed odłączeniem/powrotem odśwież listę urządzeń
   i dopasuj po identyfikatorze instancji PnP — między kliknięciem a działaniem urządzenie
   mogło zniknąć lub zostać podmienione.
6. **Bezpieczne domyślne ustawienia.** Urządzeń „nieremovable” nie pokazujemy domyślnie
   (`show_all_storage_devices = false`), zatrzymywanie dysku domyślnie wył., force-kill wymaga
   zaznaczenia ryzyka w UI. Nie zmieniaj tych domyśleń bez osobnej decyzji projektowej.
7. **Operacje destrukcyjne testujemy tylko na jednorazowym nośniku USB** (pendrive testowy),
   nigdy na jedynych kopiach danych. Patrz macierz testów sprzętowych w `plan-dzialania.md`.

## Architektura — gdzie co żyje

| Crate | Rola | Granice |
|---|---|---|
| `crates/ejectra-core` | model urządzeń, trait `DeviceProvider`, konfiguracja TOML, glob/selekcja, `MockProvider` | zero Win32, zero UI; testowalny na Linuxie |
| `crates/ejectra-windows` | implementacja Win32 (FFI): wykrywanie, odłączanie, blokady, przywracanie, motyw | poza Windows zwraca mock; logika biznesowa NIE tu |
| `crates/ejectra-cli` | bin `ejectra-cli`: `list/eject/locks/return`, kody wyjścia 0/2/3/4 | cienka warstwa nad core+windows |
| `apps/ejectra` | bin `ejectra`: natywne GUI Win32, zasobnik, skróty, praca w wątkach | Win32 w GUI tylko do rysowania i powłoki; operacje na urządzeniach przez `DeviceProvider`, wynik jako `Event` |

Reguły:
- Nowa funkcjonalność systemowa = nowa metoda traitu w core + implementacja Windows + mock +
  testy core. Nie dodawaj wywołań Win32 do GUI/CLI (omijają workera i testy).
- FFI trzymamy ręcznie (bez `windows-rs`) w **jednym** pliku `crates/ejectra-windows/src/platform.rs`.
  Każda nowa funkcja FFI wymaga komentarza z biblioteką DLL i przeznaczeniem oraz — jeśli to czysta
  logika (parsowanie, klasyfikacja) — testów jednostkowych obok istniejących.
- UI w PL (polskie napisy), identyfikatory i logi techniczne po angielsku. i18n to faza 7+ (patrz plan).
- GUI: pożyczka stanu `APP` nigdy nie obejmuje wywołań pompujących komunikaty (menu, okienka).
- Wyłączanie na stałe tylko dla węzłów `USB\\…`, nigdy kontrolerów ani dysku systemowego.

## Konwencje kodu

- Rust 2021, MSRV z `Cargo.toml` workspace (1.88+). `cargo fmt --all` przed commitem (CI docelowo `--check`),
  `cargo clippy` bez ostrzeżeń w core/windows/cli.
- Błędy: `ejectra_core::Error` (thiserror) w górę; `unwrap()` tylko w testach i miejscach,
  gdzie invariant jest oczywisty i udokumentowany. W ścieżkach usuwania/kończenia procesów: żadnych panik.
- Nigdy nie `unwrap()` na `Mutex::lock()` bez uzasadnienia — poison traktuj jak błąd stanu.
- Nie wypisuj poświadczeń, numerów seryjnych prywatnego sprzętu itp. do logów w repozytorium.

## Build i testy

```powershell
# Windows (pełny zakres)
cargo test --workspace
cargo build --release -p ejectra -p ejectra-cli

# Linux/lokalnie bez Windows (provider mock, szybkie testy rdzenia)
cargo test -p ejectra-core -p ejectra-windows -p ejectra-cli
cargo run -p ejectra-cli -- list
```

Cel musi być Windows 10/11 x64. Kompilacja skrośna z Linuksa:
`cargo build --release --target x86_64-pc-windows-gnu` (MinGW-w64).
Test w Wine nie zastępuje testu na prawdziwym pendrivie (Wine nie ma węzłów PnP USB).

## Sterowniki i podpisywanie (wiedza, której nie wolno zgubić)

- **Ejectra v1 nie ma własnego drivera jądrowego.** Używa wyłącznie publicznych API user-mode
  i podpisanych sterowników Microsoft/producentów (disk.sys, storport, usbhub…). Dlatego nie potrzebuje
  certyfikatu EV, testów HLK ani WHQL. Nie dodawaj `.sys` bez osobnej decyzji i analizy w `docs/podpisywanie.md`.
- Podpisujemy **binaria** (Authenticode): docelowo Azure Trusted Signing (chmura) albo lokalny certyfikat
  do testów. Skrypty: `scripts/build-release.ps1`, `scripts/sign.ps1`. Niepodpisane buildy oznaczaj wprost
  jako `unsigned` (SmartScreen). Szczegóły: `docs/podpisywanie.md`.
- Jeśli kiedyś helper jądrowy: tylko przez Microsoft Partner Center (attestation lub WHQL/HLK),
  Secure Boot odrzuca niepodpisane sterowniki. To osobny projekt, nie „drobna zmiana”.

## Dokumentacja — co aktualizować razem z kodem

| Zmiana | Zaktualizuj |
|---|---|
| Nowa metoda providera / plik / przepływ | `docs/struktura.md` |
| Nowe zachowanie vs Safely Remove/Zentimo/konkurencja | `docs/porownania.md` |
| Zakończony etap, zmiana zakresu ryzyk | `docs/plan-dzialania.md` (odhacz kryteria wyjścia) |
| Nowy sposób budowania/podpisywania | `docs/podpisywanie.md` + skrypty |
| Zmiana komend CLI / kodów wyjścia | `README.md` (sekcja CLI) |

## Czego NIE robić

- Nie kopiuj kodu konkurencji (Safely Remove, Zentimo są zamknięte; USB Disk Ejector ma własną licencję/estetykę kodu —
  inspirujemy się zachowaniem i semantyką CLI, nie przepisujemy implementacji).
- Nie dodawaj telemetrii, analityki ani „phone-home” — program ma działać w 100% lokalnie.
- Nie zmieniaj nazw binarek (`ejectra.exe`, `ejectra-cli.exe`) ani formatu `config.toml` bez migracji wstecznej.
- Nie commituj `target/`, artefaktów `.zip/.msi`, lokalnego `config.toml` ani kluczy/certyfikatów.
