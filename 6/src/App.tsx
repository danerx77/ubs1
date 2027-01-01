import ikona from "./assets/ikona.png";

const steps = [
  "Zamknij starą Ejectrę (ikona przy zegarze → Zakończ) i rozpakuj nową.",
  "Odłącz urządzenie, potem zaznacz je i kliknij „Przywróć”.",
  "Za pierwszym razem kliknij „Tak” i zgódź się w oknie Windows. To jedyne pytanie.",
  "Następne przywracania działają bez okien, także po restarcie komputera.",
];

const fixes: [string, string][] = [
  ["Przywracanie", "Program resetuje port USB. Wcześniej tylko wyłączał i włączał urządzenie, co przy kodzie 47 nie działa."],
  ["Pytanie o zgodę", "Pojawia się raz, zamiast przy każdym kliknięciu."],
  ["Błędy", "Nieudane przywracanie pokazuje komunikat. Wcześniej błąd był pomijany."],
  ["Widoczność", "Na karcie widać „Przywracanie…”."],
];

export default function App() {
  return (
    <div className="min-h-screen bg-slate-100 text-slate-900">
      <main className="mx-auto max-w-2xl space-y-8 px-5 py-10">
        <header className="flex items-center gap-4">
          <img src={ikona} alt="" className="h-14 w-14" />
          <div>
            <h1 className="text-3xl font-bold">Ejectra 0.1.3</h1>
            <p className="text-slate-600">Poprawione „Przywróć”</p>
          </div>
        </header>

        <div className="flex flex-wrap gap-3">
          <a href="./ejectra-0.1.3-win64.zip" download className="rounded-lg bg-blue-700 px-5 py-3 font-semibold text-white hover:bg-blue-800">
            Pobierz program (ZIP)
          </a>
          <a href="./ejectra-0.1.3-zrodla.zip" download className="rounded-lg border border-slate-300 bg-white px-5 py-3 font-semibold hover:bg-slate-50">
            Pobierz cały projekt (źródła)
          </a>
        </div>

        <p className="rounded-lg border border-amber-300 bg-amber-50 p-4 text-sm">
          Przywracania nie dało się sprawdzić na prawdziwym dysku USB. Jeśli nie zadziała, wyślij
          „Diagnostykę wykrywania” — ma teraz sekcję „Przywracanie”. Plik nie jest podpisany.
        </p>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Jak sprawdzić</h2>
          <ol className="list-decimal space-y-1 pl-5">
            {steps.map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
        </section>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Co się zmieniło</h2>
          <dl className="divide-y divide-slate-200 rounded-lg border border-slate-200 bg-white">
            {fixes.map(([title, text]) => (
              <div key={title} className="p-4">
                <dt className="font-semibold">{title}</dt>
                <dd className="text-slate-700">{text}</dd>
              </div>
            ))}
          </dl>
        </section>
      </main>
    </div>
  );
}
