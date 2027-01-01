import okno from "./assets/okno.png";
import blokady from "./assets/blokady.png";
import ikona from "./assets/ikona.png";
import pendrive from "./assets/pendrive.png";
import dysk from "./assets/dysk.png";
import karta from "./assets/karta.png";

const fixes: [string, string, string][] = [
  ["Pliki exe w głównym folderze", "build.bat kopiował je obok siebie.", "Teraz exe, ZIP i suma SHA256 trafiają do dist\\."],
  ["Projekt w podfolderze", "Wszystko leżało w ejectra/.", "Cargo.toml, build.bat, apps/ i crates/ są w głównym folderze."],
  ["Brak ikony", "Program ładował zasób nr 2, a ikona ma numer 1.", "Ikona jest w oknie, na pasku tytułu i w zasobniku."],
  ["Niewyraźna ikona dysku", "Mała, szara ikona systemowa.", "Trzy własne ikony: pendrive, dysk, karta."],
  ["Długa cisza po „Odłącz”", "Brak informacji, wolne skanowanie i blokujące przyciski okienka.", "„Odłączanie…” od razu, sprawdzanie blokad w tle."],
  ["Nie dało się odłączyć", "Po wecie Windows nie było innej drogi.", "Ponowienie po zwolnieniu wolumenu i „Wymuś odłączenie”."],
  ["Numer wersji", "0.4.0", "0.1.1"],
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
            <h1 className="text-3xl font-bold">Ejectra 0.1.1</h1>
            <p className="text-slate-600">Bezpieczne odłączanie USB dla Windows — podgląd zmian.</p>
          </div>
        </header>

        <p className="rounded-lg border border-amber-300 bg-amber-50 p-4 text-sm">
          To strona z opisem, nie sam program. Program budujesz plikiem <b>build.bat</b>, a wynik jest w{" "}
          <b>dist\</b>. Zrzuty pochodzą z trybu demo pod Wine. Odłączania prawdziwego dysku USB nie dało się
          sprawdzić — zrób to na swoim Windows.
        </p>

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
          <h2 className="mb-3 text-xl font-semibold">Nowe ikony</h2>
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
          <h2 className="text-xl font-semibold">Okno programu</h2>
          <img src={okno} alt="Okno Ejectry z trzema urządzeniami" className="w-full rounded-lg border border-slate-300" />
          <h2 className="pt-4 text-xl font-semibold">Gdy coś blokuje dysk</h2>
          <img src={blokady} alt="Lista programów blokujących i przycisk Wymuś odłączenie" className="w-full max-w-2xl rounded-lg border border-slate-300" />
        </section>
      </main>
    </div>
  );
}
