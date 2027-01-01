import okno from "./assets/okno.png";
import okienko from "./assets/okienko.png";
import ikona from "./assets/ikona.png";
import pendrive from "./assets/pendrive.png";
import dysk from "./assets/dysk.png";
import karta from "./assets/karta.png";

const fixes: [string, string, string][] = [
  ["Dysk się nie odłączał", "Błąd Win32 158. Dwie stałe były zamienione, więc wolumen nigdy nie był demontowany.", "Demontaż działa, zwykły i wymuszony."],
  ["Duże okno po lewym kliku", "Otwierało się główne okno.", "Małe okienko przy zegarze. Główne okno: dwuklik lub zębatka."],
  ["WinRust trzymał pendrive", "Otwarty folder na dysku blokował odłączenie.", "Ejectra prosi o zamknięcie kart, a potem okna. Procesów nie zabija."],
  ["„Nie wykryto programu”", "Otwarte uchwyty były niewidoczne.", "Lista pokazuje programy z otwartym plikiem lub folderem."],
  ["Świecąca dioda", "Pendrive tylko znikał z systemu.", "Dostaje też „wysuń nośnik”. Nie każdy model zgasi diodę."],
  ["Ikona", "Niebieski kafel z zielonym kółkiem.", "Sam pendrive."],
];

const icons = [
  { src: ikona, label: "Program" },
  { src: pendrive, label: "Pendrive" },
  { src: dysk, label: "Dysk zewnętrzny" },
  { src: karta, label: "Czytnik kart" },
];

export default function App() {
  return (
    <div className="min-h-screen bg-slate-100 text-slate-900">
      <main className="mx-auto max-w-4xl space-y-10 px-5 py-10">
        <header className="flex items-center gap-4">
          <img src={ikona} alt="Ikona Ejectry" className="h-16 w-16" />
          <div>
            <h1 className="text-3xl font-bold">Ejectra 0.1.2</h1>
            <p className="text-slate-600">Bezpieczne odłączanie USB dla Windows — podgląd zmian.</p>
          </div>
        </header>

        <div className="space-y-3">
          <a
            href="./ejectra-0.1.2-win64.zip"
            download
            className="inline-block rounded-lg bg-blue-700 px-5 py-3 font-semibold text-white hover:bg-blue-800"
          >
            Pobierz program (Windows 64-bit, ZIP)
          </a>
          <p className="rounded-lg border border-amber-300 bg-amber-50 p-4 text-sm">
            Plik nie jest podpisany, więc Windows może pokazać ostrzeżenie. Zrzuty pochodzą z trybu demo pod
            Wine. Odłączania prawdziwego dysku USB nie dało się tu sprawdzić.
          </p>
        </div>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Nowe okienko po lewym kliku</h2>
          <img src={okienko} alt="Małe okienko z listą urządzeń" className="w-80 max-w-full rounded-lg border border-slate-300" />
        </section>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Co poprawiono</h2>
          <ul className="divide-y divide-slate-200 rounded-lg border border-slate-200 bg-white">
            {fixes.map(([title, before, after]) => (
              <li key={title} className="grid gap-1 p-4 sm:grid-cols-[14rem_1fr]">
                <span className="font-semibold">{title}</span>
                <span className="text-sm">
                  <span className="block text-slate-500">Było: {before}</span>
                  <span className="block">Jest: {after}</span>
                </span>
              </li>
            ))}
          </ul>
        </section>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Ikony</h2>
          <div className="grid grid-cols-2 gap-3 sm:grid-cols-4">
            {icons.map((i) => (
              <figure key={i.label} className="rounded-lg border border-slate-200 bg-white p-4 text-center">
                <img src={i.src} alt={i.label} className="mx-auto h-20 w-20" />
                <figcaption className="mt-2 text-sm">{i.label}</figcaption>
              </figure>
            ))}
          </div>
        </section>

        <section className="space-y-4">
          <h2 className="text-xl font-semibold">Główne okno</h2>
          <img src={okno} alt="Okno Ejectry z trzema urządzeniami" className="w-full rounded-lg border border-slate-300" />
        </section>
      </main>
    </div>
  );
}
