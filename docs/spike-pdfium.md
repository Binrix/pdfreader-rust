# Renderer-Spike: PDFium

Stand 21.12.2026 · PDFium 8179 über pdfium-render 0.9.8 · Release-Build · AMD Ryzen 5 2600X (6 Kerne), 16 GB RAM, Windows 11

## Ergebnis in Kürze

- **Öffnen ist unabhängig von der Seitenzahl**: 0,2 ms bei 1 und 100 Seiten, 4 ms bei 5.000 Seiten (20 MB). PDFium liest die Datei stückweise über einen `Cursor` auf die geteilten Bytes, ohne Kopie.
- **Textseiten sind schnell**: erste Seite in ~18 ms (Zoom 1,5), Ziel 200 ms deutlich erreicht.
- **Echte Dateien ebenso**: drei PDFs aus dem Corpus (Folien und eine LaTeX-Klausur), erste Seite in 6–22 ms, langsamste Seite 57 ms. Darstellung bei Sichtprüfung korrekt.
- **Komplexe Seiten verfehlen das Ziel mit 256-px-Kacheln**: 216 ms für die erste Seite bei 10.000 Vektorobjekten. Jeder Render-Aufruf hat einen festen Grundaufwand von grob 6 ms bei dieser Seite, egal wie klein die Kachel ist.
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

Die Kosten wachsen mit der Zahl der Aufrufe, nicht mit der Pixelfläche. Bei Textseiten fällt das nicht ins Gewicht (0,4–0,6 ms pro Kachel).

### Seite in der Dokumentmitte

Die erste Kachel von Seite 2.500 in `text-5000` kostet einmalig ~30 ms gegenüber 1,4 ms bei `text-100`. PDFium durchläuft dabei den Seitenbaum (hier eine flache Liste mit 5.000 Einträgen). Danach ist jede Seite gleich schnell.

## Folgerungen für das Konzept

1. **Kacheln an PDFium anpassen.** Feste 256-px-Kacheln passen nicht. Besser: den sichtbaren Ausschnitt einer Seite in einem Aufruf rendern (oder 1024-px-Kacheln) und erst für die GPU in 256er-Stücke zerlegen. Das ist im nächsten Spike-Schritt zu messen.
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

Mit `--pages 1000` werden alle Seiten gerendert, und die langsamste wird zusätzlich als Bild gespeichert.
