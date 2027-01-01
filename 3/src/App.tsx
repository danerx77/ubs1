// Strona pobierania. Sam program (Rust) leży w całości w folderze `ejectra/`.
import zipUrl from "./assets/ejectra.zip?url";
import okno from "./assets/okno.png";
import ikona from "./assets/ikona.png";

const fixes = [
  [
    "Dyski USB są wykrywane",
    "Identyfikator interfejsu dysków miał zły jeden bajt (FB8F zamiast FB8B), więc Windows zwracał pustą listę.",
  ],
  [
    "Lewy klik otwiera okno",
    "Okno pojawia się przy zegarze. Prawy klik pokazuje menu z urządzeniami i poleceniami.",
  ],
  ["Nowa ikona", "W exe, oknie i zasobniku. Wcześniej pliku ikony w ogóle brakowało."],
  ["Porządek i dokumentacja", "Wszystko w ejectra/, szczegółowy AGENTS.md i docs/funkcje.md."],
];

const steps = [
  "Zakończ starą Ejectrę (prawy klik ikony → Zakończ).",
  "Pobierz ZIP i rozpakuj go. W środku jest tylko folder ejectra.",
  "Uruchom ejectra\\ejectra.exe albo zbuduj go samodzielnie przez build.bat.",
  "Kliknij ikonę przy zegarze. W „O programie” musi być wersja 0.4.0.",
];

export default function App() {
  return (
    <main className="min-h-screen bg-slate-100 px-5 py-10 text-slate-900">
      <div className="mx-auto max-w-3xl space-y-8">
        <header className="flex items-center gap-4">
          <img src={ikona} alt="Ikona Ejectry" className="h-16 w-16" />
          <div>
            <h1 className="text-3xl font-bold">Ejectra 0.4.0</h1>
            <p className="text-slate-600">Bezpieczne odłączanie USB w Windows 10/11</p>
          </div>
        </header>

        <a
          href={zipUrl}
          download="ejectra-0.4.0.zip"
          className="inline-block rounded-lg bg-blue-700 px-6 py-3 font-semibold text-white hover:bg-blue-800"
        >
          Pobierz folder ejectra (ZIP)
        </a>

        <figure>
          <img src={okno} alt="Okno programu w trybie demo" className="w-full rounded-xl border border-slate-300" />
          <figcaption className="mt-2 text-sm text-slate-600">
            Tryb demo uruchomiony w Wine. Na Windows karty mają systemowe ikony dysków.
          </figcaption>
        </figure>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Co poprawiono</h2>
          <dl className="space-y-3">
            {fixes.map(([title, text]) => (
              <div key={title}>
                <dt className="font-semibold">{title}</dt>
                <dd className="text-slate-600">{text}</dd>
              </div>
            ))}
          </dl>
        </section>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Jak uruchomić</h2>
          <ol className="list-decimal space-y-1 pl-5">
            {steps.map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
          <p className="mt-3 text-sm text-slate-600">
            Pliki exe nie są podpisane, więc SmartScreen może ostrzec. Wykrywanie prawdziwego dysku USB trzeba
            sprawdzić na Twoim komputerze. Jeśli dysku nadal brak, wyślij „Diagnostykę wykrywania”.
          </p>
        </section>
      </div>
    </main>
  );
}
