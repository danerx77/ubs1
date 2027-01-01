const added = [
  ["Wykrywanie dysków", "Dysk bez czytelnego systemu plików (BitLocker, ext4, niesformatowany) nie jest już chowany w menu. Dysk, który nie odpowie na zapytanie o numer, zostaje na liście. Doszła „Diagnostyka wykrywania”."],
  ["Nowy wygląd", "Karty urządzeń z paskiem zajętości, motyw jasny i ciemny."],
  ["Ikona i skrót dla urządzenia", "Ustawiane osobno dla każdego dysku."],
  ["Wyłączanie na stałe", "Z możliwością ponownego włączenia."],
  ["Odłącz i zatrzymaj dysk", "Z okna programu. Wymaga administratora."],
  ["Reguły autorun", "Okno do dodawania, zmiany i usuwania."],
  ["Co blokuje", "Wykrywa też program, który tylko stoi w folderze na pendrivie."],
  ["Porządek w plikach", "Wszystko w folderze ejectra, build.bat kładzie pliki .exe obok siebie. Zasady wyglądu i układu są wpisane do AGENTS.md."],
];

const shots = [
  ["okno", "Okno główne (tryb demo)"],
  ["ciemny", "Motyw ciemny po odłączeniu dysku"],
  ["menu", "Menu urządzenia"],
  ["blokady", "Programy stojące w folderze na dysku"],
];

export default function Home() {
  return (
    <main className="mx-auto max-w-3xl px-5 py-10">
      <h1 className="text-3xl font-bold">Ejectra 0.3</h1>
      <p className="mt-2 text-lg">Twój projekt rozbudowany, bez pisania od nowa. Program dla Windows 10/11 (64-bit).</p>

      <div className="mt-6 flex flex-wrap gap-3">
        <a href="/downloads/ejectra.zip" download className="rounded-lg bg-blue-700 px-5 py-3 font-semibold text-white hover:bg-blue-800">
          Pobierz cały folder ejectra (ZIP)
        </a>
        <a href="/downloads/ejectra.exe" download className="rounded-lg border border-slate-400 bg-white px-5 py-3 font-semibold hover:bg-slate-50">
          Tylko ejectra.exe
        </a>
      </div>

      <div className="mt-6 rounded-lg border border-amber-400 bg-amber-50 p-4 text-sm">
        <b>Nie sprawdziłem tego na prawdziwym pendrivie ani dysku USB.</b> Testy odbyły się w Wine (emulacja Windows),
        które nie ma urządzeń USB. Jeśli program nadal nie widzi dysku, kliknij „Więcej… → Diagnostyka wykrywania” i
        przyślij mi ten plik. Najpierw testuj na nośniku bez ważnych danych. Plik nie jest podpisany, więc SmartScreen
        może ostrzec.
      </div>

      <h2 className="mt-10 text-xl font-bold">Co zrobione</h2>
      <dl className="mt-3 space-y-3">
        {added.map(([title, text]) => (
          <div key={title}>
            <dt className="font-semibold">{title}</dt>
            <dd className="text-slate-600">{text}</dd>
          </div>
        ))}
      </dl>

      <h2 className="mt-10 text-xl font-bold">Jak wgrać na GitHub</h2>
      <p className="mt-2">
        Rozpakuj ZIP. W repozytorium <code>ubs1</code> usuń folder <code>1</code> i wgraj na jego miejsce folder{" "}
        <code>ejectra</code>. Budowanie: dwuklik w <code>build.bat</code>.
      </p>

      <h2 className="mt-10 text-xl font-bold">Zrzuty ekranu</h2>
      {shots.map(([name, caption]) => (
        <figure key={name} className="mt-4">
          {/* eslint-disable-next-line @next/next/no-img-element */}
          <img src={`/shots/${name}.jpg`} alt={caption} className="w-full rounded-lg border border-slate-300" />
          <figcaption className="mt-1 text-sm text-slate-500">{caption}</figcaption>
        </figure>
      ))}
    </main>
  );
}
