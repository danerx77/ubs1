import exeUrl from "./assets/ejectra.exe?url";
import srcUrl from "./assets/ejectra-src.zip?url";
import menuImg from "./assets/menu.png";
import blockedImg from "./assets/blocked.png";

const fixes = [
  ["Nie dało się odczytać urządzeń z systemu", "Brakowało pola cbSize w wywołaniu SetupAPI, więc program nie dostawał identyfikatora żadnego dysku."],
  ["Odłączanie trafiało w zły węzeł", "Żądanie szło do samego dysku. Teraz idzie do urządzenia USB nad nim."],
  ["Zasobnik nie reagował", "Schowane okno egui przestawało przetwarzać zdarzenia. Interfejs jest teraz natywny (Win32)."],
  ["„Co blokuje” nie miało jak działać", "Restart Manager przyjmuje pliki, a dostawał katalog dysku (E:\\)."],
  ["Dyski USB typu UASP były ukrywane", "O tym, czy dysk jest USB, decyduje teraz typ magistrali, a nie nazwa."],
  ["Błędny kod „brak uprawnień”", "Poprawiony na wartość z nagłówków Windows."],
  ["Autorun nie działał w oknie", "Reguły z config.toml uruchamiają się teraz także z interfejsu."],
];

export default function App() {
  return (
    <main className="mx-auto max-w-3xl px-5 py-10 text-slate-800">
      <h1 className="text-3xl font-bold text-slate-900">Ejectra 0.2</h1>
      <p className="mt-2 text-lg">Bezpieczne odłączanie USB w Rust, z obsługą wzorowaną na USB Safely Remove.</p>

      <div className="mt-6 flex flex-wrap gap-3">
        <a href={exeUrl} download="ejectra.exe" className="rounded bg-blue-600 px-5 py-3 font-semibold text-white hover:bg-blue-700">
          Pobierz ejectra.exe (Windows 10/11, 64-bit)
        </a>
        <a href={srcUrl} download="ejectra-src.zip" className="rounded border border-slate-400 px-5 py-3 font-semibold hover:bg-slate-100">
          Pobierz kod źródłowy (ZIP)
        </a>
      </div>

      <p className="mt-5 rounded border border-amber-400 bg-amber-50 p-4 text-sm">
        <b>Sprawdzone tylko w Wine (emulacja Windows), nie na prawdziwym pendrivie.</b> Najpierw uruchom{" "}
        <code className="font-mono">ejectra.exe --demo</code> (nie rusza dysków), a potem przetestuj na pendrivie bez
        ważnych danych. Plik nie jest podpisany, więc SmartScreen może ostrzec: „Więcej informacji” → „Uruchom mimo to”.
      </p>

      <h2 className="mt-10 text-xl font-bold">Jak używać</h2>
      <ul className="mt-3 list-disc space-y-1 pl-5">
        <li><b>Lewy klik</b> ikony przy zegarze: menu urządzeń. Klik w urządzenie je odłącza.</li>
        <li><b>Prawy klik na urządzeniu</b> w tym menu: otwórz, co blokuje, zmień nazwę, ukryj.</li>
        <li><b>Prawy klik ikony</b>: okno programu, opcje (w tym autostart), zakończ.</li>
        <li><b>Ctrl+Alt+E</b>: menu z dowolnego programu.</li>
        <li><b>Przywróć</b> odłączone urządzenie: wymaga zgody administratora.</li>
      </ul>

      <h2 className="mt-10 text-xl font-bold">Wygląd</h2>
      <p className="mt-1 text-sm text-slate-500">
        Zrzuty z trybu demo w Wine. Zielone kwadraty to ikony zastępcze; w Windows program prosi o systemowe ikony dysków.
      </p>
      <img src={menuImg} alt="Okno programu i menu odłączania w zasobniku" className="mt-3 w-full border border-slate-300" />
      <img src={blockedImg} alt="Okno z programem blokującym urządzenie" className="mt-4 w-full max-w-lg border border-slate-300" />

      <h2 className="mt-10 text-xl font-bold">Dlaczego wcześniej nie działało</h2>
      <dl className="mt-3 space-y-3">
        {fixes.map(([title, text]) => (
          <div key={title}>
            <dt className="font-semibold">{title}</dt>
            <dd className="text-slate-600">{text}</dd>
          </div>
        ))}
      </dl>

      <h2 className="mt-10 text-xl font-bold">Czego brakuje względem USB Safely Remove</h2>
      <p className="mt-2">
        Nie ma ikon ani skrótów ustawianych osobno dla urządzeń, trwałego wyłączania urządzeń, odcinania zasilania z
        okna ani okna do edycji reguł autorun. „Co blokuje” może nie wykryć programu, który tylko stoi w folderze na
        pendrivie.
      </p>

      <h2 className="mt-10 text-xl font-bold">Budowanie ze źródeł</h2>
      <p className="mt-2">
        Rozpakuj ZIP i uruchom <code className="font-mono">build.bat</code>. Żeby wgrać zmiany na GitHub, skopiuj
        zawartość folderu do swojego repozytorium i usuń stare pliki{" "}
        <code className="font-mono">apps/ejectra/src/tray.rs, hotkey.rs, icon.rs</code>.
      </p>
    </main>
  );
}
