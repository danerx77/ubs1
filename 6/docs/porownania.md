# Porównanie: Ejectra i inne programy

Stan na wersję **0.1.3**. Źródła to strony i repozytoria wskazane przez właściciela (lista na końcu).
Opisy cudzych programów to deklaracje ich autorów — nie testowaliśmy ich.

Legenda: ✅ jest · 🟡 częściowo · ❌ brak · — nie dotyczy

## Stan obecny

| Element | Stan |
|---|---|
| Odłączanie | ✅ potwierdzone przez właściciela na Windows 10 |
| Przywracanie | 🟡 przebudowane w 0.1.3 (reset portu USB) — **czeka na sprawdzenie na prawdziwym sprzęcie** |
| Przywracanie bez okna UAC | 🟡 po jednej zgodzie; działa dla konta z uprawnieniami administratora |

## 1. Windows — programy do odłączania

| Funkcja | Ejectra 0.1.3 | Windows | USB Safely Remove | Zentimo | USB Disk Ejector | Let Go |
|---|:-:|:-:|:-:|:-:|:-:|:-:|
| Cena | darmowy | w systemie | płatny | płatny | darmowy | darmowy |
| Otwarte źródła | ✅ | ❌ | ❌ | ❌ | ✅ | ✅ |
| **Odłączanie** | | | | | | |
| Lista urządzeń z prawdziwymi nazwami | ✅ | 🟡 | ✅ | ✅ | ✅ | ✅ |
| Odłączenie jednym kliknięciem | ✅ | ❌ | ✅ | ✅ | ✅ | ✅ |
| Odłącz wszystkie naraz | ✅ | ❌ | ✅ | ✅ | ❌ | ❌ |
| Partycje jednego dysku jako jedna pozycja | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Wymuszone odłączenie | ✅ po zgodzie | ❌ | ✅ | ✅ | ❌ | ✅ po zgodzie |
| Zatrzymanie talerzy / zasilania | 🟡 | ❌ | ✅ | ✅ | ❌ | ❌ |
| Karty w czytniku pojedynczo | ✅ | 🟡 | ✅ | ✅ | ✅ | ❌ |
| SATA / FireWire | 🟡 | 🟡 | ✅ | ✅ | 🟡 FireWire | ❌ |
| SATA bez „bezpiecznego usuwania” (przez wyłączenie) | ❌ | ❌ | 🟡 | ✅ | ❌ | ❌ |
| **Przywracanie** | | | | | | |
| Lista odłączonych, jeszcze nie wyjętych | ✅ | ❌ | ✅ | ✅ | ❌ | ❌ |
| „Przywróć” bez wyjmowania | 🟡 (do sprawdzenia) | ❌ | ✅ | ✅ | ❌ | ❌ |
| Bez pytania UAC przy każdym kliknięciu | ✅ po 1 zgodzie | — | ✅ (usługa z instalatora) | ✅ | — | — |
| **Blokady** | | | | | | |
| Pokazuje programy blokujące | ✅ | ❌ | ✅ | ✅ | ❌ | ✅ |
| Prosi program o zamknięcie | ✅ | ❌ | ✅ | ✅ | 🟡 | ✅ |
| Zamyka pojedyncze pliki | ❌ celowo | ❌ | ✅ | ✅ | ❌ | ❌ |
| Zamyka okna Eksploratora z dysku | ✅ | 🟡 | ✅ | ✅ | ✅ | ❌ |
| Zamyka programy uruchomione z dysku | 🟡 po zgodzie | ❌ | ✅ | ✅ | ✅ | ✅ |
| **Wygoda** | | | | | | |
| Ikona w zasobniku | ✅ | ✅ | ✅ | ✅ | ✅ | ✅ |
| Małe okienko po lewym kliku | ✅ | ❌ | 🟡 | ✅ | ❌ | ✅ |
| Zmiana nazwy i ikony, ukrywanie | ✅ | ❌ | ✅ | ✅ | ❌ | ❌ |
| Wolne miejsce i rozmiar | ✅ | ❌ | ❌ | ✅ | ❌ | ❌ |
| Skróty klawiszowe | ✅ | ❌ | ✅ | ✅ | ✅ | ❌ |
| Ciemny / jasny motyw | ✅ | 🟡 | 🟡 skórki | 🟡 skórki | ❌ | ✅ |
| Start z Windows | ✅ | ✅ | ✅ | ✅ | ❌ | 🟡 ręcznie |
| Przenośny (bez instalacji) | ✅ | — | ❌ | ❌ | ✅ | ✅ |
| Wyłączenie urządzenia na stałe | ✅ | 🟡 Menedżer urządzeń | ✅ | 🟡 | ❌ | ❌ |
| Przypomnienie o zapomnianym urządzeniu | ❌ | ❌ | ✅ | ❌ brak danych | ❌ | ❌ |
| **Automatyzacja** | | | | | | |
| Autorun po podłączeniu | ✅ | 🟡 | ✅ | ✅ | ❌ | ❌ |
| Autorun **przed** odłączeniem | ✅ | ❌ | ✅ | ✅ | ❌ | ❌ |
| Wiersz poleceń | ✅ | ❌ | ✅ | ✅ | ✅ | ❌ |
| **Dyski** | | | | | | |
| Zarządzanie literami | ❌ | 🟡 Zarządzanie dyskami | ✅ | ✅ | ❌ | ❌ |
| Montowanie jako folder NTFS | ❌ | 🟡 | ❌ | ✅ | ❌ | ❌ |
| Test prędkości | ❌ | ❌ | ❌ | ✅ | ❌ | ❌ |
| Szybkie uruchamianie programów z dysku | ❌ | ❌ | ❌ | ✅ | ❌ | ❌ |
| VeraCrypt / TrueCrypt w menu | 🟡 przez autorun | ❌ | 🟡 autorun | ✅ | ❌ | ❌ |
| Skórki, przenoszenie ustawień z dyskiem | ❌ | ❌ | ✅ | ✅ | 🟡 | ❌ |

## 2. macOS — inne podejście (montowanie i odmontowanie)

Te programy nie działają na Windows. Pokazują pomysły, które można wziąć.

| Funkcja | Ejectra | MountMate | Jettison | AMBerDisk |
|---|:-:|:-:|:-:|:-:|
| Odłączanie z paska / zasobnika | ✅ | ✅ | ✅ | 🟡 |
| Ponowne podłączenie bez wyjmowania | 🟡 | ✅ | ✅ | ✅ |
| Odłączanie przy uśpieniu, montowanie po wybudzeniu | ❌ | ✅ | ✅ (główna funkcja) | ❌ |
| Wszystkie naraz | ✅ odłączanie | ✅ | ✅ | ❌ |
| Blokowanie automontowania wybranych dysków | 🟡 wyłącz na stałe | ✅ | ❌ | ✅ (główna funkcja) |
| Montowanie tylko do odczytu | ❌ | ✅ | ❌ | ✅ |
| Skrypt po podłączeniu | ✅ | 🟡 Skróty | ❌ | ✅ |
| Udziały sieciowe, dyski szyfrowane | ❌ | ✅ | ❌ | ❌ |
| Ostrzeżenia SMART i „prawie pełny” | ❌ | ✅ | ❌ | ❌ |

macOS montuje i odmontowuje wolumeny systemowo, dlatego tam ponowne podłączenie jest proste.
Windows po „bezpiecznym usunięciu” zatrzymuje urządzenie (kod 47) i trzeba zresetować port USB.

## 3. Kontrola dostępu do USB

**Ratool** (Removable Access Tool, sordum.org; ten sam program co na AlternativeTo) to inna kategoria.
Nie służy do odłączania.

| Funkcja | Ejectra | Ratool |
|---|:-:|:-:|
| Bezpieczne odłączanie i przywracanie | ✅ | 🟡 tylko „usuń sprzęt” |
| Blokada wszystkich pamięci USB | ❌ | ✅ |
| Tylko do odczytu | ❌ | ✅ |
| Biała lista urządzeń | ❌ | ✅ |
| Blokada telefonów (WPD) i CD/DVD | ❌ | ✅ |
| Hasło na ustawienia | ❌ | ✅ |
| Wyłączenie jednego urządzenia | ✅ | ❌ |

## 4. Czego Ejectrze brakuje — propozycje według przydatności

1. Potwierdzenie przywracania na prawdziwym sprzęcie (najważniejsze).
2. Odłączanie przed uśpieniem komputera (jak Jettison).
3. Przypomnienie o niewyjętym pendrivie przy zamykaniu Windows (jak USB Safely Remove).
4. Zarządzanie literami dysków (jak Zentimo).
5. Tryb „tylko do odczytu” (jak Ratool, AMBerDisk).
6. Test prędkości (jak Zentimo).

Nie planujemy: zamykania cudzych pojedynczych uchwytów (grozi utratą danych) ani własnego sterownika.

## Historia zmian

### 0.1.3
- **Przywracanie:** zamiast wyłącz/włącz (nie działa dla kodu 47) reset portu USB
  (`IOCTL_USB_HUB_CYCLE_PORT`), z dwoma planami zapasowymi i sprawdzeniem, czy urządzenie naprawdę działa.
- **Bez okna UAC:** jedna zgoda, potem zadanie w Harmonogramie zadań.
- Błąd przywracania jest pokazywany (wcześniej kod wyjścia pomocnika był ignorowany).
- Na karcie widać „Przywracanie…”, przycisk jest wtedy wyłączony.
- Diagnostyka ma sekcję „Przywracanie”.

### 0.1.2
- Naprawione odłączanie (zamienione stałe `FSCTL_UNLOCK_VOLUME` i `FSCTL_DISMOUNT_VOLUME`).
- Małe okienko po lewym kliku, nowa ikona, zamykanie okien z dysku, wykrywanie otwartych uchwytów.

### 0.1.1
- Projekt w głównym folderze, ikony, „Odłączanie…”, wymuszone odłączenie.

## Źródła

- <https://safelyremove.com/en/usbsafelyremove-vs-windows.htm> (kolumna Windows)
- <https://safelyremove.com/features.htm>, <https://safelyremove.com/en/help/index.htm>
- <https://zentimo.com/features.htm>
- <https://github.com/bgbennyboy/USB-Disk-Ejector>
- <https://github.com/domjancik/let-go>
- <https://github.com/homielab/mountmate>
- <https://apps.kpchew.com/amberdisk/>
- <https://stclairsoft.com/Jettison/>
- <https://www.sordum.org/8104/ratool-v1-4-removable-access-tool/>
- <https://alternativeto.net/software/removable-access-tool/about/> — strona nie dała się pobrać
- Technika przywracania: <https://www.uwe-sieber.de/drivetools_e.html>
