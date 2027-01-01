# Ejectra — bezpieczne odłączanie USB (jak USB Safely Remove)

Program w Rust z natywnym interfejsem Windows: menu przy zegarze, okno z kartami urządzeń,
skróty klawiszowe, lista programów blokujących, reguły autorun i CLI. Bez własnego sterownika.

## Przywracanie odłączonego urządzenia

Zaznacz urządzenie „Można wyjąć” i kliknij **Przywróć**. Za pierwszym razem Ejectra zapyta,
czy włączyć działanie bez pytań — Windows pokaże okno zgody **jeden raz**. Potem nie pyta.
Dla dysków USB SATA włącz to przed pierwszym odłączeniem: „Więcej…” → „Działanie bez pytań UAC:
włącz / wyłącz” (tym samym poleceniem wyłączysz je przed usunięciem programu).

## Budowanie

Dwuklik w `build.bat`. Pierwszy raz doinstaluje Rust i narzędzia C++ (kilka GB). Gotowe
`ejectra.exe`, `ejectra-cli.exe` i paczka ZIP pojawiają się w folderze **`dist\`**.
Przebieg budowania zapisuje się w `log.txt`.
Przed przebudową zamknij działający program (ikona przy zegarze → Zakończ).

## Używanie

| Czynność | Jak |
|---|---|
| Otwórz okno | lewy klik ikony przy zegarze |
| Odłącz urządzenie | przycisk „Odłącz” / klawisz Delete, albo prawy klik ikony → klik w urządzenie |
| Więcej poleceń | prawy klik na karcie urządzenia albo przycisk „Więcej…” |
| Odłącz i zatrzymaj dysk | menu urządzenia (pyta o administratora); na stałe: Opcje → „Zatrzymuj dysk przy odłączaniu” |
| Własna ikona i skrót | menu urządzenia → „Ikona i skrót klawiszowy…” |
| Wyłącz na stałe / włącz | menu urządzenia → „Wyłącz na stałe…”; włączenie: przycisk „Przywróć” na wyłączonej karcie |
| Nie daje się odłączyć | w okienku blokad albo w menu urządzenia → „Wymuś odłączenie” (niezapisane dane mogą przepaść) |
| Przywróć odłączone | przycisk „Przywróć” (pyta o administratora) |
| Zamknij sam otwarty plik | okienko blokad → „Zamknij plik” |
| Programy z dysku, przypomnienia | Opcje (domyślnie włączone) |
| Reguły autorun | prawy klik ikony albo „Więcej…” → „Reguły autorun…” |
| Motyw jasny / ciemny | Opcje → Motyw |
| Próba bez prawdziwych dysków | `ejectra.exe --demo` |

„Zatrzymaj dysk” wysyła do dysku polecenie zatrzymania (SCSI STOP), a potem go odłącza.
Nie gwarantuje odcięcia napięcia na porcie: to zależy od sprzętu, a niektóre mostki USB-SATA
odrzucają to polecenie (program wtedy o tym informuje).

„Co blokuje” sprawdza otwarte pliki (Restart Manager), programy uruchomione z urządzenia
i programy, które tylko stoją w folderze na nim. Bez uprawnień administratora nie widzi
wnętrza procesów innych użytkowników.

## Program nie widzi dysku?

Upewnij się, że „O programie” pokazuje 0.1.4.

1. Prawy klik ikony → „Diagnostyka wykrywania” (albo `ejectra-cli diag`). Otworzy się plik z tym,
   co zgłasza Windows: litery, dyski fizyczne, typ magistrali i urządzenia USB.
2. Sprawdź w „Zarządzaniu dyskami” Windows, czy dysk tam jest. Jeśli nie, to problem
   sterownika, kabla lub zasilania, a nie programu.
3. Telefony i aparaty (MTP/PTP) nie są dyskami i nie pojawią się na liście.
4. Raport z diagnostyki dołącz do zgłoszenia błędu.

Pełna lista możliwości: [docs/funkcje.md](docs/funkcje.md).

Dokumentacja projektu: [funkcje](docs/funkcje.md) · [struktura](docs/struktura.md) · [porównania](docs/porownania.md) ·
[plan](docs/plan-dzialania.md) · [podpisywanie](docs/podpisywanie.md) · [AGENTS.md](AGENTS.md).

## CLI — składnia i kody wyjścia

```text
ejectra-cli list [--json]
ejectra-cli eject (--letter E | --name WZORZEC | --label WZORZEC | --mountpoint ŚCIEŻKA | --this-drive)
                  [--power-off] [--media-only] [--entire-device] [--unlock-soft] [--force]
ejectra-cli locks <selekcja jak wyżej>
ejectra-cli diag                   # raport wykrywania
ejectra-cli return <selekcja>      # działa dla urządzeń odłączonych w bieżącej sesji GUI (patrz plan, faza 6)
```

| Kod | Znaczenie |
|---|---|
| `0` | sukces |
| `2` | nie znaleziono urządzenia / złe wywołanie |
| `3` | urządzenie jest używane (weto) — właściciele blokad wypisani |
| `4` | brak uprawnień (uruchom jako administrator) |
| `1` | inny błąd |

Wzorce nazw/etykiet używają `*` jako „dowolny ciąg” (bez względu na wielkość liter),
jak `/REMOVENAME "*SANDISK*"` w USB Disk Ejector. `--unlock-soft` przy wecie delikatnie
zamyka blokujące aplikacje i ponawia odłączenie raz (nigdy nie zabija procesów).

## Konfiguracja

Domyślnie: `%APPDATA%\Ejectra\config.toml`. Tryb przenośny: połóż pusty `portable.txt`
obok `ejectra.exe`, a konfiguracja będzie tam obok (jak USB Disk Ejector).

Najważniejsze opcje: `hotkey`, `theme` (`system|dark|light`), `power_off_on_eject`,
`minimize_to_tray`, `show_all_storage_devices`, własne nazwy urządzeń, ukrywanie urządzeń
z menu, reguły `autorun` — pełny schemat z przykładem: [`struktura.md`](docs/struktura.md) §8.

## Build i wydanie

```bat
build.bat                        # auto-instalacja brakow (1. raz) + build release -> dist\ + ZIP;
                                 # przebieg zapisywany do log.txt, okno nie zamyka sie po cichu
```

```powershell
.\scripts\build-release.ps1     # testy + build release + portable ZIP + SHA256 (build NIEPODPISANY)
.\scripts\sign.ps1 -Mode Local -Thumbprint <TWÓJ_CERT>   # podpis + timestamp + weryfikacja (patrz docs/podpisywanie.md)
```

Niepodpisane buildy działają, ale Windows SmartScreen pokaże „nieznany wydawca”.
Docelowe wydanie 1.0 podpisujemy przez Azure Trusted Signing — procedura i uzasadnienie
braku własnego sterownika: [`docs/podpisywanie.md`](docs/podpisywanie.md).

## Bezpieczeństwo użycia

* Odłączaj tylko urządzenia, na których nie masz jedynych kopii danych — program nie zastąpi kopii zapasowej.
* „Zakończ proces” w panelu blokad może utracić niezapisane dane w tym programie — aplikacja zawsze pyta
  (pytanie „Tak/Nie”) i weryfikuje, że PID nadal należy do tego samego procesu.
* Brak wykrytych blokad nie jest gwarancją (pliki mapowane w pamięci / uchwyty jądrowe mogą być niewidoczne) —
  zwracanie uwagi na to jest częścią interfejsu, nie przypisem.

## Licencja

MIT OR Apache-2.0 (do wyboru — patrz `Cargo.toml`). Nazwy USB Safely Remove / Zentimo / Windows
należą do ich właścicieli; Ejectra jest niezależnym projektem inspirowanym ich sposobem działania
(analiza: [`porownania.md`](docs/porownania.md)).
