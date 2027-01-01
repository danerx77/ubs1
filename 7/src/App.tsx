import ikona from "./assets/ikona.png";

const steps = [
  "Zamknij starą Ejectrę (ikona przy zegarze → Zakończ program) i rozpakuj nową.",
  "Zanim odłączysz dysk USB SATA: Więcej… → „Działanie bez pytań UAC: włącz / wyłącz” i zgódź się w oknie Windows. To jedyne pytanie (po aktualizacji trzeba je potwierdzić jeszcze raz).",
  "Odłącz dysk i poczekaj, aż talerz stanie.",
  "Kliknij „Przywróć”. Dysk powinien wrócić bez wyjmowania kabla.",
  "Jeśli nie wróci: Więcej… → Diagnostyka wykrywania i wyślij cały raport.",
];

const changes: [string, string][] = [
  ["Dyski USB SATA", "Nowy sposób odłączania i przywracania. Nie wymaga resetu portu, który Twój sterownik VIA odrzucał."],
  ["Bez okien UAC", "Po jednej zgodzie: przywracanie, odłączanie, wymuszanie, zatrzymywanie i wyłączanie."],
  ["Zamknij plik", "W okienku blokad zamykasz sam plik, bez zamykania programu."],
  ["Programy z dysku", "Są kończone przy odłączaniu bez pytania. Niezapisane w nich dane przepadną. Wyłączysz to w Opcjach."],
  ["Przypomnienia", "3 minuty po odłączeniu oraz przy zamykaniu Windows."],
];

export default function App() {
  return (
    <div className="min-h-screen bg-slate-100 text-slate-900">
      <main className="mx-auto max-w-2xl space-y-8 px-5 py-10">
        <header className="flex items-center gap-4">
          <img src={ikona} alt="" className="h-14 w-14" />
          <div>
            <h1 className="text-3xl font-bold">Ejectra 0.1.4</h1>
            <p className="text-slate-600">Bezpieczne odłączanie i przywracanie USB</p>
          </div>
        </header>

        <div className="flex flex-wrap gap-3">
          <a href="./ejectra-0.1.4-win64.zip" download className="rounded-lg bg-blue-700 px-5 py-3 font-semibold text-white hover:bg-blue-800">
            Pobierz program (ZIP)
          </a>
          <a href="./ejectra-0.1.4-zrodla.zip" download className="rounded-lg border border-slate-300 bg-white px-5 py-3 font-semibold hover:bg-slate-50">
            Pobierz cały projekt (źródła)
          </a>
        </div>

        <p className="rounded-lg border border-amber-300 bg-amber-50 p-4 text-sm">
          Nowych funkcji nie dało się sprawdzić na prawdziwym dysku USB. Pierwszą próbę zrób na dysku
          z kopią danych. Plik nie jest podpisany cyfrowo.
        </p>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Jak sprawdzić dysk</h2>
          <ol className="list-decimal space-y-1 pl-5">
            {steps.map((step) => (
              <li key={step}>{step}</li>
            ))}
          </ol>
        </section>

        <section>
          <h2 className="mb-3 text-xl font-semibold">Co nowego</h2>
          <dl className="divide-y divide-slate-200 rounded-lg border border-slate-200 bg-white">
            {changes.map(([title, text]) => (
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
