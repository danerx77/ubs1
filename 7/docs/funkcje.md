# Ejectra 0.1.4 — co jest w programie

Bezpieczne odłączanie urządzeń USB w Windows 10/11, wzorowane na USB Safely Remove.
Program działa w całości lokalnie, bez reklam i telemetrii. Nie instaluje sterowników.

## Obsługiwane urządzenia

Pendrive'y, dyski zewnętrzne HDD/SSD (USB 2.0 i 3.x, także UASP), czytniki kart, karty SD/MMC,
dyski FireWire. Dyski SATA hot-plug — jeśli Windows oznacza je jako usuwalne.
Partycje jednego dysku są jedną pozycją. Dysk systemowy nie jest nigdy pokazywany.

## Zasobnik (ikona przy zegarze)

| Akcja | Efekt |
|---|---|
| Lewy klik / dwuklik | okno programu w rogu ekranu |
| Prawy klik | menu: urządzenia (klik = odłącz) i polecenia programu |
| Prawy klik na urządzeniu w menu | otwórz, co blokuje, nazwa, ikona/skrót, ukryj, zatrzymaj, wyłącz |
| `Ctrl+Alt+E` (do zmiany) | to samo menu z klawiatury |

Jeśli ikona siedzi w ukrytych ikonach (strzałka `^`), przeciągnij ją na pasek, żeby była zawsze widoczna.

## Okno

- Karty urządzeń: litery, rodzaj, etykiety, system plików, pasek zajętości, wolne miejsce, stan.
- Przyciski: Odłącz, Przywróć, Otwórz, Co blokuje?, Więcej…, Opcje, Odśwież.
- Klawisze: `Enter` otwórz, `Delete` odłącz, `F5` odśwież, `Esc` schowaj.
- Motyw jasny, ciemny albo jak w Windows.

## Odłączanie

- Bezpieczne odłączanie tą samą drogą co Windows (`CM_Request_Device_EjectW`).
- Czytnik kart: wysuwana jest karta, czytnik zostaje.
- „Odłącz wszystkie”.
- „Wymuś odłączenie” — demontuje wolumeny mimo otwartych plików, po potwierdzeniu
  (dla dysków USB zwykle pyta o administratora; niezapisane dane mogą przepaść).
- „Odłącz i zatrzymaj dysk”: zrzut buforów i zatrzymanie talerzy (administrator;
  nie każda obudowa USB to obsługuje — program o tym informuje).
- „Przywróć” — urządzenie wraca bez wyjmowania z portu (administrator).
- „Wyłącz na stałe” i ponowne włączenie (administrator).

## Co blokuje urządzenie

Lista programów: każdy otwarty plik osobno, programy uruchomione z dysku i programy „stojące”
w folderze na dysku. Można zamknąć sam plik, poprosić program o zamknięcie albo zakończyć go
(po potwierdzeniu). Programy **uruchomione z dysku** są przy odłączaniu kończone bez pytania —
niezapisane w nich dane przepadną (Opcje, żeby wyłączyć).

## Przypomnienia

Po 3 minutach od odłączenia, jeśli urządzenie nadal jest w porcie (`remind_after_eject_minutes`),
oraz przy zamykaniu Windows / wylogowaniu, gdy w porcie jest pendrive, karta albo odłączone
urządzenie (`remind_on_shutdown`). Program musi działać.

## Ustawienia urządzenia

Własna nazwa, własna ikona (`.ico`, `.exe`, `.dll,numer`), własny skrót odłączający, ukrycie w menu.

## Autorun

Uruchamianie programów: po podłączeniu, **przed** odłączeniem (np. kopia zapasowa — błąd programu
wstrzymuje odłączanie), po odłączeniu i po wyjęciu. `%DRIVE%` = litera dysku.

## Opcje

Start z Windows, chowanie do zasobnika, powiadomienia, wszystkie dyski, zatrzymywanie dysku,
działanie lewego kliknięcia, kończenie programów z dysku, przypomnienia, skrót menu, motyw,
przywrócenie ukrytych.

Ustawienia: `%APPDATA%\Ejectra\config.toml`. Tryb przenośny: utwórz plik `portable.txt`
obok `ejectra.exe`.

## Wiersz poleceń (`ejectra-cli.exe`)

```text
ejectra-cli list [--json]
ejectra-cli eject  --letter E | --name "*SANDISK*" | --label X | --mountpoint P | --this-drive
                   [--power-off] [--media-only] [--entire-device] [--unlock-soft] [--force]
ejectra-cli locks  --letter E
ejectra-cli return --letter E
ejectra-cli diag
```

Kody wyjścia: `0` sukces, `2` nie znaleziono, `3` zablokowane, `4` brak uprawnień, `1` inny błąd.

## Czego jeszcze nie ma (względem USB Safely Remove)

- wykrywania samego okna Eksploratora na liście blokad,
- zarządzania literami dysków (przypisywanie, ukrywanie pustych slotów),
- instalatora, podpisu cyfrowego i automatycznych aktualizacji,
- innych języków niż polski,
- `ejectra-cli return` po odłączeniu w osobnym uruchomieniu — odłączonego dysku nie ma już pod literą;
  przywracaj z okna programu, które go pamięta.

## Przywracanie i praca bez UAC (0.1.4)

Jedna zgoda administratora („Więcej…” → „Działanie bez pytań UAC”), potem bez okien. Dla dysków
USB SATA włącz to **przed** odłączeniem — wtedy są odłączane tak, że da się je pewnie przywrócić.
Opis działania: `AGENTS.md`, „Historia błędów”.
