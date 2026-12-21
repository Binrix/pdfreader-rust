# Renderer-Spike: PDFium

Stand 21.12.2026 · PDFium 8179 über pdfium-render 0.9.8 · Release-Build · AMD Ryzen 5 2600X (6 Kerne), 16 GB RAM, Windows 11

## Ergebnis in Kürze

- **Öffnen ist unabhängig von der Seitenzahl**: 0,2 ms bei 1 und 100 Seiten, 4 ms bei 5.000 Seiten (20 MB). PDFium liest die Datei stückweise über einen `Cursor` auf die geteilten Bytes, ohne Kopie.
- **Textseiten sind schnell**: erste Seite in ~18 ms (Zoom 1,5), Ziel 200 ms deutlich erreicht.
- **Echte Dateien ebenso**: drei PDFs aus dem Corpus (Folien und eine LaTeX-Klausur), erste Seite in 6–22 ms, langsamste Seite 57 ms. Darstellung bei Sichtprüfung korrekt.
- **Komplexe Seiten verfehlen das Ziel mit 256-px-Kacheln knapp**: 217 ms für die erste Seite bei 10.000 Vektorobjekten. Mit 1024-px-Kacheln sind es 168 ms. Größere Render-Aufrufe sparen 20–30 %, mehr nicht: Der Großteil der Zeit ist echte Rasterarbeit, die mit der Pixelfläche wächst. Jeder zusätzliche Aufruf kostet auf dieser Seite etwa 2,5 ms, auf Textseiten 0,2 ms.
- **PDFium rendert in einem Prozess nie parallel.** pdfium-render serialisiert jeden Aufruf über eine globale Sperre. Parallele Kacheln brauchen mehrere Prozesse.
- **Kalter Start**: Der allererste Textaufruf nach dem Booten dauerte einmalig 352 ms (Schriften-Suche des Systems), danach nie wieder.

## Messung

Synthetische Dateien aus `render-spike gen`, Zoom 1,5 (≈108 dpi), Median aus drei Läufen, alle Zeiten in ms:

| Datei | Seiten | Öffnen | Erste Seite | Kacheln | Kachel Ø | Kachel max | Folgeseite Ø | Kachel Dokumentmitte |
|---|---:|---:|---:|---:|---:|---:|---:|---:|
| text-1 | 1 | 0,2 | 18,7 | 20 | 0,5 | 1,0 | – | – |
| text-100 | 100 | 0,2 | 13,8 | 20 | 0,5 | 1,0 | 13,0 | 1,4 |
| text-5000 | 5.000 | 4,2 | 17,6 | 20 | 0,5 | 1,0 | 12,7 | 29,6 |
| vector-heavy | 3 | 5,4 | 216,5 | 20 | 9,4 | 22,7 | 209,6 | 5,0 |

„Erste Seite“ = Öffnen + alle Kacheln von Seite 1. Die Bibliothek selbst lädt in ~8 ms.

### Echte Dateien aus dem Corpus

Alle Seiten gerendert, Zoom 1,5, Median aus drei Läufen:

| Datei | Art | Seiten | Öffnen | Erste Seite | Kacheln | Folgeseite Ø | Langsamste Seite |
|---|---|---:|---:|---:|---:|---:|---:|
| 02B Feature Engineering | Folien 16:9, Code, Bilder | 37 | 1,0 | 12,6 | 15 | 8,8 | S. 11: 19,2 |
| adml_sample_exam | LaTeX, Vektordiagramme, Formeln | 8 | 2,9 | 21,5 | 20 | 14,3 | S. 8: 26,3 |
| lial-sw-08-folien | Beamer-Folien, Rastergrafik | 26 | 0,8 | 6,4 | 6 | 8,4 | S. 7: 57,4 |

Sichtprüfung von Seite 1 und der jeweils langsamsten Seite: Rastergrafiken, Farben, Monospace-Schrift mit Syntaxfarben, LaTeX-Schriften, Formeln, Pfeile und Ankreuzkästchen werden korrekt dargestellt; an Kachelgrenzen keine Nähte. Typische Dokumente sind damit weit von der Grenze entfernt, an die die synthetische Vektorseite stößt.

### Seiten-Cache

Die erste Fassung lud die Seite für jede Kachel neu. PDFium parst dabei jedes Mal den ganzen Inhaltsstrom:

| Datei | ohne Cache | mit Cache (8 Seiten) |
|---|---:|---:|
| text-1, erste Seite | 24,0 | 18,7 |
| vector-heavy, erste Seite | 696,2 | 216,5 |

### Kachelgröße gegen Zoom (vector-heavy)

| Zoom | Kacheln | pro Kachel | ganze Seite |
|---:|---:|---:|---:|
| 0,3 | 1 | 35,7 | 36 |
| 0,6 | 4 | 17,5 | 70 |
| 1,5 | 20 | 9,5 | 190 |
| 3,0 | 70 | 6,8 | 476 |

Diese erste Messung legte nahe, dass vor allem die Zahl der Aufrufe zählt. Die Messreihe im nächsten Abschnitt korrigiert das: Die Pixelfläche dominiert, die Aufrufzahl kommt obendrauf.

### Größere Render-Aufrufe

Kantenlänge per `--tile` (256, 512, 1024 px oder ganze Seite), erste Seite in ms, Median aus drei Läufen:

| Datei | Zoom | 256 px | 512 px | 1024 px | ganze Seite |
|---|---:|---:|---:|---:|---:|
| text-1 | 1,5 | 20,0 *(20 Aufrufe)* | 19,3 *(6)* | 18,1 *(2)* | 19,0 *(1)* |
| text-5000 | 1,5 | 17,6 | 15,7 | 14,2 | 14,2 |
| vector-heavy | 1,5 | 217,1 | 185,3 | 168,4 | 168,2 |
| text-1 | 3,0 | 41,6 *(70)* | 43,5 *(20)* | 42,0 *(6)* | 41,0 *(1)* |
| text-5000 | 3,0 | 45,7 | 39,2 | 36,7 | 38,7 |
| vector-heavy | 3,0 | 507,0 | 400,8 | 354,3 | 368,0 |

- 1024 px ist so schnell wie die ganze Seite, bei hohem Zoom sogar etwas schneller, und hält einzelne Aufrufe kleiner.
- Pro zusätzlichem Aufruf: vector-heavy (256 → 1024 px) bei Zoom 1,5 rund 2,7 ms, bei Zoom 3 rund 2,4 ms; Textseiten rund 0,2 ms.
- Die Vektorseite bleibt auch als Ganzes bei 168 ms (Zoom 1,5) und 354 ms (Zoom 3): Das ist PDFiums Rasterzeit für 10.000 Rechtecke und 2.000 Linien, nicht Kachel-Overhead.
- Die Corpus-Dateien sind in dieser Reihe nicht enthalten, weil sie zum Zeitpunkt der Messung nicht mehr im Ordner lagen.

### Seite in der Dokumentmitte

Die erste Kachel von Seite 2.500 in `text-5000` kostet einmalig ~30 ms gegenüber 1,4 ms bei `text-100`. PDFium durchläuft dabei den Seitenbaum (hier eine flache Liste mit 5.000 Einträgen). Danach ist jede Seite gleich schnell.

## Folgerungen für das Konzept

1. **1024-px-Render-Aufrufe, 256-px-GPU-Kacheln.** Gemessen 20–30 % schneller als 256er-Aufrufe und so schnell wie ganze Seiten, bei begrenzter Bitmap-Größe (max. 4 MB pro Aufruf). Die Kantenlänge ist jetzt Teil von `TileRequest`; das Backend kann so je nach Seite und Zoom wählen. Für sehr komplexe Seiten reicht das allein nicht: Dort hilft nur, zuerst eine niedrige Auflösung zu zeigen und dann nachzuschärfen (wie im Konzept vorgesehen).
2. **Parallelität über Prozesse.** Ein Pool aus 2–4 Render-Prozessen, die je eine Seite übernehmen. Das bringt zusätzlich Absturzisolation: Ein PDFium-Fehler in einer kaputten Datei reißt die App nicht mit.
3. **Seiten-Cache gehört in jedes Backend.** Der Renderer-Trait bleibt, die Backends halten zuletzt benutzte Seiten offen.
4. **Schriften beim Start vorwärmen.** Eine unsichtbare Mini-Seite rendern, während das Fenster aufgeht, verschiebt den einmaligen Kaltstart von ~350 ms aus dem sichtbaren Pfad.
5. **Abbruch wirkt nur zwischen Kacheln.** pdfium-render bietet das schrittweise Rendern von PDFium nicht an; eine laufende Kachel läuft zu Ende. Mit größeren Render-Aufrufen wird das wichtiger.

## Was noch fehlt

- **Mehr echte PDFs**: Der Corpus hat drei Dateien, alle Folien oder Textsatz. Es fehlen Scans (JBIG2, CCITT), Formulare, sehr große Bilder, Transparenz, eingebettete und fehlende Schriften sowie absichtlich kaputte Dateien.
- **Speicherbedarf**: noch nicht gemessen.
- **Vergleich mit hayro** über denselben `Renderer`-Trait und dasselbe Messwerkzeug.

## Nachmessen

```powershell
.\tools\fetch-pdfium.ps1
```

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

```powershell
cargo run --release -p render-spike -- run --pages 1000 target/spike/synthetic corpus
```

Mit `--pages 1000` werden alle Seiten gerendert, und die langsamste wird zusätzlich als Bild gespeichert. `--tile 1024` (oder `512`, `page`) ändert die Größe der Render-Aufrufe, `--scale 3` den Zoom.
