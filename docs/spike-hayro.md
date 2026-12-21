# Renderer-Spike: hayro im Vergleich mit PDFium

Stand 21.12.2026 · hayro 0.10.0 (vello_cpu 0.4) gegen PDFium 8179 · Release-Build · AMD Ryzen 5 2600X (6 Kerne), 16 GB RAM, Windows 11

Vorarbeit und PDFium-Details: [spike-pdfium.md](spike-pdfium.md)

## Ergebnis in Kürze

- **hayro braucht große Render-Aufrufe.** Jeder Aufruf interpretiert die ganze Seite neu. Mit 256-px-Kacheln ist hayro auf Textseiten 3–5× langsamer als PDFium. Mit 1024-px-Aufrufen ist es auf einer einzelnen Textseite gleichauf (15 statt 19 ms), im 5.000-Seiten-Dokument wegen des langsameren Öffnens und Interpretierens langsamer (26 statt 14 ms).
- **Auf komplexen Seiten ist hayro deutlich schneller**: Die Vektorseite (10.000 Rechtecke, 2.000 Linien) braucht 83 ms statt 173 ms, mit vier Raster-Threads 44 ms. Damit fällt sie unter das 200-ms-Ziel, das PDFium hier verfehlt.
- **Parallelität ohne Prozesse.** hayro hat keinen globalen Zustand: Jedes Dokument läuft auf eigenem Thread, und vello_cpu kann eine Seite auf mehrere Threads verteilen, pixelgleich zum Einzel-Thread.
- **Öffnen wächst mit der Seitenzahl.** hayro baut beim Öffnen die komplette Seitenliste auf: 12 ms bei 5.000 Seiten gegenüber 4 ms bei PDFium. Für Dokumente mit einigen Tausend Seiten unkritisch, aber nicht „gleich schnell“ wie im Konzept gefordert.
- **Darstellung gleich, Feinheiten verschieden.** Auf den synthetischen Seiten sind Inhalt und Lage identisch; Unterschiede bei Kantenglättung, Linienstärke und Schriftersatz. Die Darstellungstreue auf echten Dateien ist noch nicht geprüft, weil der Corpus derzeit leer ist.

## Messung

Synthetische Dateien, erste Seite in ms (Öffnen + alle Kacheln von Seite 1), Median aus drei Läufen. „hayro ×4“ = vier zusätzliche Raster-Threads.

| Datei | Zoom | Kachel | PDFium | hayro | hayro ×4 |
|---|---:|---:|---:|---:|---:|
| text-1 | 1,5 | 256 | 20,0 | 58,0 | 71,4 |
| text-1 | 1,5 | 1024 | 18,7 | **14,8** | 14,6 |
| text-1 | 3,0 | 256 | 38,0 | 202,3 | 255,6 |
| text-1 | 3,0 | 1024 | 40,7 | 43,1 | 43,7 |
| text-5000 | 1,5 | 256 | 17,8 | 71,6 | 80,6 |
| text-5000 | 1,5 | 1024 | **14,4** | 25,9 | 26,1 |
| text-5000 | 3,0 | 256 | 45,7 | 199,4 | 251,8 |
| text-5000 | 3,0 | 1024 | **35,1** | 55,8 | 54,9 |
| vector-heavy | 1,5 | 256 | 224,5 | 183,7 | 161,6 |
| vector-heavy | 1,5 | 1024 | 173,1 | 83,4 | **43,6** |
| vector-heavy | 3,0 | 256 | 512,1 | 555,3 | 539,1 |
| vector-heavy | 3,0 | 1024 | 344,2 | 176,8 | **107,1** |

Weitere Werte (1024 px, Zoom 1,5):

| | PDFium | hayro | hayro ×4 |
|---|---:|---:|---:|
| Öffnen text-5000 | 4,1 | 12,3 | 12,6 |
| Folgeseite Ø text-5000 | 9,1 | 13,6 | 13,3 |
| Folgeseite Ø vector-heavy | 167,4 | 82,3 | 43,3 |

### Was die Zahlen zeigen

- **Kosten pro Aufruf**: bei hayro rund 2,4 ms auf einer einfachen Textseite (256 → 1024 px), bei PDFium rund 0,1–0,2 ms. hayro interpretiert für jeden Aufruf den Inhaltsstrom der Seite; PDFium hält die geparste Seite im Seiten-Cache.
- **Rasterarbeit**: Wo die Pixelfläche dominiert (vector-heavy), ist hayro auf einem Thread doppelt so schnell wie PDFium.
- **Raster-Threads** helfen nur, wenn das Rastern dominiert. Auf Textseiten bringen sie nichts, mit kleinen Kacheln kosten sie sogar Zeit.

## Darstellung

`render-spike diff` vergleicht die Seitenbilder beider Backends (1024 px, Zoom 1,5):

| Seite | Mittlere Abweichung | Sichtbar abweichende Pixel |
|---|---:|---:|
| text-1 | 4,7 / 255 | 6,6 % |
| text-5000, S. 1–2 | 4,7–4,8 / 255 | 6,7 % |
| vector-heavy, S. 1–3 | 7,6 / 255 | 14,2 % |

Sichtprüfung: Text, Rechtecke und Linien liegen bei beiden an derselben Stelle. Die Abweichungen sind Kantenglättung, etwas andere Linienstärke und – bei Text – Schriftersatz: Die synthetischen Dateien nutzen die nicht eingebettete Standardschrift Helvetica, die PDFium durch eine Systemschrift und hayro durch eine mitgelieferte Schrift ersetzt. hayro mit vier Raster-Threads ist pixelgleich zu hayro mit einem.

Laut hayro-Dokumentation fehlen noch isolierte und Knockout-Transparenzgruppen sowie kleinere Funktionen; die Testsuite umfasst über 1.500 PDFs aus pdf.js und PDFBox.

## Architektur

| | PDFium | hayro |
|---|---|---|
| Sprache, Lizenz | C++, BSD | Rust ohne `unsafe`, MIT/Apache-2.0 |
| Verteilung | eigene DLL je Plattform (7,5 MB), zur Laufzeit geladen | im Binary, keine Zusatzdateien |
| Parallelität | eine globale Sperre pro Prozess; parallel nur mit mehreren Prozessen | ein Thread pro Dokument, dazu Raster-Threads pro Seite |
| Fehler in kaputten Dateien | kann den Prozess abstürzen lassen | Panic beendet nur den Dokument-Thread |
| Öffnen | lazy, unabhängig von der Seitenzahl | baut die Seitenliste vollständig auf |
| Kosten pro Render-Aufruf | klein (geparste Seite gecacht) | groß (Seite wird neu interpretiert) |

## Folgerungen

1. **Beide Backends bleiben hinter dem Trait**, die Entscheidung fällt auf echten Dateien: Darstellungstreue ist das letzte offene Kriterium, und dafür fehlen Corpus-Dateien (Scans, Formulare, Transparenz, eingebettete und fehlende Schriften, kaputte Dateien).
2. **hayro ist der aussichtsreichere Kandidat für den Kern**, falls die Treue reicht: schneller auf komplexen Seiten, parallel ohne Prozess-Pool, keine DLL, speichersicher beim Parsen fremder Dateien – genau die Ziele des Konzepts.
3. **Render-Aufrufe groß halten, und für hayro die Interpretation cachen.** Mit hayro sind 1024 px oder ganze sichtbare Seitenausschnitte Pflicht. Noch besser wäre, die interpretierte Seite einmal als Szene aufzuzeichnen und nur das Rastern pro Kachel zu wiederholen; das ist mit `render_into` heute nicht vorgesehen und wäre ein Beitrag zu hayro oder eine eigene Schicht.
4. **Raster-Threads abhängig von der Seite**: ein Thread für Textseiten, mehrere für komplexe Seiten. Die Rasterzeit der vorigen Seite ist ein brauchbarer Schätzer.
5. **Öffnen großer Dokumente beobachten**: 12 ms bei 5.000 Seiten ist unkritisch; bei 50.000 Seiten wäre es spürbar. Ein Lazy-Seitenbaum wäre ebenfalls ein Beitrag zu hayro.

## Nachmessen

```powershell
cargo run --release -p render-spike -- run --backend hayro --tile 1024 target/spike/synthetic
```

```powershell
cargo run --release -p render-spike -- run --backend hayro --raster-threads 4 --tile 1024 --out target/spike/hayro-mt target/spike/synthetic
```

```powershell
cargo run --release -p render-spike -- diff target/spike/pdfium target/spike/hayro
```

`diff` vergleicht alle gleichnamigen Seitenbilder zweier Ausgabeordner.
