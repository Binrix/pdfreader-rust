# Flüssiger zoomen, weniger Speicher

Stand: 23. Dezember 2026. Umgesetzt sind die Vorschläge 2, 5 und 7 aus der Bewertung des Viewer-Kerns und 3, 4 und 11 aus der Bewertung des Renderers.

Kurzfassung: Beim Zoomen und Scrollen fallen praktisch keine Bilder mehr aus (Median je Abschnitt 0, einmal 1; vorher bis 7). Der UI-Thread braucht für ein Bild im Median höchstens 4 ms, vorher bis 16. Wer lange herumzoomt, merkt den größten Unterschied: Nach 48 Zoomschritten ist `irs-p17-2023` nach 23 statt 132 ms scharf und belegt 525 statt 1.266 MB.

## Was sich geändert hat

- **Zuschneiden im Render-Thread:** Der Render-Thread schneidet seine Kachel selbst in 256er-Stücke und schreibt sie gleich in Slints Puffer (`Job::cut`). Vorher kopierte der UI-Thread jede Kachel zweimal. `blatt-view` weiß weiterhin nichts von Slint, der Pixelpuffer ist ein Typparameter, siehe [viewer-kern.md](viewer-kern.md). Miniaturen gehen denselben Weg, am Stück.
- **Direkt rastern:** hayros Ergebnis entsteht sofort im Puffer der Kachel, statt erst in einer `Pixmap` und dann als Kopie.
- **Nur nötige Ersatzstufen:** siehe [unten](#ersatzstufen).
- **Hochlade-Grenze nach Sichtbarkeit:** siehe [unten](#hochlade-grenze).
- **hayros Speicher wird regelmäßig geleert:** siehe [unten](#hayros-speicher).
- **Segment-Heap von Windows:** ein Eintrag im Manifest der Programmdatei, siehe [unten](#segment-heap).
- **Lesbarkeit:** `worker` in `blatt-render-hayro` ist jetzt die Struktur `Painter` mit einer Methode `render`. Lässt sich ihr Thread nicht starten, heißt der Fehler `Thread` und nicht mehr „cannot load PDF“.

## Ersatzstufen

Fehlt eine scharfe Kachel, geht der Kern die alten Zoomstufen von der besten zur schlechtesten durch und hört nach der ersten auf, die die Lücke allein füllt. Vorher nahm er alle. Unter der besten waren sie unsichtbar, wurden aber hochgeladen und durften nicht verdrängt werden. Nach vielen Zoomschritten waren das über 1.000 Texturen in einem Bild.

**Keine neuen Löcher:** Im Versuch der Bewertung galt eine Lücke schon als gefüllt, wenn bis zu Breite plus Höhe an Quadratpixeln fehlten. Damit wären kleine weiße Löcher möglich gewesen; ein Test stellt so einen Fall nach. Jetzt darf nichts fehlen. Die Ausnahme von weniger als einem Pixel am rechten und unteren Seitenrand, die es hier zuerst gab, ist mit dem [Strecken der Seiten](seitenrand.md) entfallen. Ein Zufallstest vergleicht 400 Ansichten Pixel für Pixel mit „alle Stufen zeichnen“ und findet keinen Unterschied.

## Hochlade-Grenze

Neue sichtbare Kacheln verteilt `backlog` auf mehrere Bilder. Ob eine Kachel zählt, entscheidet jetzt, ob die Ansicht **jetzt** auf sie wartet (`Viewer::is_awaited`), nicht mehr die Priorität beim Abholen des Auftrags.

Die Grenze ist weiter sinnvoll, war aber zu eng. Gemessen mit `--bench-zoom`, 3 Läufe, Versuchs-Build ohne LTO:

| Render-Kacheln je Bild | `irs-p17-2023`: scharf | verpasst | text-100: scharf | verpasst |
| --- | --- | --- | --- | --- |
| 1 (bisher) | 33–37 ms | 5 (4–8) | 29–31 ms | 6 (4–14) |
| **2** | 26–31 ms | 4 (3–5) | 22–25 ms | 16 (12–17) |
| 4 | 24–28 ms | 8 (7–8) | 21–22 ms | 11 (6–14) |

Ganz ohne Grenze wurde im normalen Ablauf (`--bench`) kaum etwas früher scharf als mit zwei Kacheln, dafür dauerten einzelne Bilder bis 16 statt 12 ms. Gewählt sind zwei. Bei text-100 kommen in dieser harten Zoomfolge dafür einige Bilder mit 13 bis 15 ms dazu, während die Ansicht stillsteht. Im normalen Ablauf bleibt es bei 0.

## hayros Speicher

hayro merkt sich jeden Buchstaben in jeder Größe und vergisst nie etwas. Einen Weg, diesen Speicher zu leeren, gibt es nicht, man kann ihn nur wegwerfen. Zwei Dinge dauern dabei:

| | freigeben nach 30 / 60 / 120 Kacheln | erste Kachel mit leerem Speicher |
| --- | --- | --- |
| `irs-p17-2023` | 3 / 5 / 12 ms | 16 statt 10 ms |
| Zeitung (`commons-napanee-express-1890`) | 15 / 44 / 107 ms | 72 statt 41 ms |
| `arxiv-maidr` | 5 / 10 / 20 ms | 25 statt 9 ms |

Deshalb wechselt nicht der Speicher, sondern der ganze Arbeiter-Thread des Dokuments (`HayroDoc::count_tile`):

- Nach 30 Kacheln übernimmt ein neuer Arbeiter die nächste Kachel, die **nicht** sichtbar ist. Sie wärmt seinen Speicher auf, bevor wieder etwas Sichtbares kommt.
- Der alte gibt seinen Speicher auf seinem eigenen Thread frei. Darauf wartet niemand.
- Braucht ein Dokument nur sichtbare Kacheln, etwa eine einzelne Seite, wechselt der Arbeiter nach 120.
- Das geöffnete Dokument teilen sich beide, es wird nicht neu gelesen. Auch die Aufzeichnungen von [Bildseiten](bildseiten.md) überstehen den Wechsel.

Alle 1.593 verglichenen Kacheln aus dem Corpus sind Pixel für Pixel gleich wie vorher, auch über Wechsel hinweg.

**Verworfen:** ein Nachfolger, der sich im Hintergrund mit einer zusätzlichen Kachel aufwärmt. Gleich schnell, aber mehr Speicher (Zeitung 672 statt 582 MB) und mehr Code.

## Segment-Heap

Windows hat zwei Speicherverwaltungen. Die ältere gibt freigewordenen Speicher an das System zurück, während sie ihre Sperre hält. Räumt ein Arbeiter auf, wartet dann auch der UI-Thread, denn alle Threads teilen sich den Heap. `crates/blatt-app/blatt.manifest` schaltet auf die neuere um, `build.rs` bettet es ein. Das ist reine Konfiguration, ohne Code und ohne Abhängigkeit. Windows vor Version 2004 übergeht den Eintrag, andere Systeme betrifft er nicht.

`--bench-zoom`, je 3 Läufe mit derselben Programmdatei, nur der Heap ist verschieden:

| | längste Arbeit, alter Heap | Segment-Heap | scharf, alter Heap | Segment-Heap |
| --- | --- | --- | --- | --- |
| Zeitung | 10,6 ms (7,7–10,7) | 4,7 ms (4,3–8,9) | 117 ms | 112 ms |
| `irs-p17-2023` | 7,1 ms (6,9–7,4) | 4,5 ms (4,3–4,8) | 26 ms | 28 ms |
| `arxiv-maidr` | 5,7 ms (5,3–7,0) | 4,5 ms (4,3–4,8) | 45 ms | 41 ms |

Dazu startet Blatt damit rund 12 ms schneller. **Preis:** rund 20 MB mehr nach dem Start; am Ende gleicht sich das aus. Ohne Fenster gemessen macht er die Zeitung außerdem 7 bis 14 ms (etwa 5 %) später scharf, im Programm geht das in der Streuung unter.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, Release-Build mit LTO. „Vorher“ ist `21a2a04` mit der erweiterten Messung. Beide Programme liefen abwechselnd, der Bildschirm war an, die übrige Last höchstens 36 %, meist unter 10 %. Angegeben ist der Median, in Klammern kleinster und größter Wert. „Verpasst“ sind Bilder über 12,5 ms, „Arbeit“ ist die längste Rechenzeit des UI-Threads für ein Bild.

### Start

`--startup`, je 7 Läufe, Fenster mit 1250×1125 Pixeln:

| | text-100 vorher | nachher | `irs-p17-2023` vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, bereits scharf | 243 ms (239–249) | 224 ms (223–256) | 247 ms (240–248) | 224 ms (223–227) |
| Fenster sichtbar | 276 ms (273–308) | 258 ms (256–317) | 298 ms (279–309) | 258 ms (257–261) |
| Arbeitsspeicher | 114 MB (114–115) | 125 MB (124–128) | 138 MB (138–139) | 144 MB (144–145) |
| Privater Speicher | 129 MB (128–130) | 139 MB (138–140) | 151 MB (151–153) | 157 MB (156–158) |

### Bildrate

`--bench`, je 3 Läufe, maximiertes Fenster.

| | `irs-p17-2023`: verpasst vorher | nachher | Arbeit vorher | nachher | text-100: verpasst vorher | nachher | Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 0 (0–0) | 0 (0–0) | 2,9 ms | 1,0 ms | 0 (0–1) | 0 (0–0) | 2,3 ms | 0,8 ms |
| Zoomstufen | 5 (5–6) | 0 (0–0) | 12,0 ms | 3,6 ms | 7 (5–7) | 0 (0–1) | 15,8 ms | 3,0 ms |
| Scrollen, 2,93 px/pt | 1 (0–2) | 0 (0–0) | 4,1 ms | 3,1 ms | 1 (0–2) | 0 (0–0) | 4,7 ms | 3,1 ms |
| Zoomen im Scrollen | 1 (1–1) | 0 (0–1) | 12,0 ms | 3,0 ms | 2 (2–2) | 1 (0–2) | 12,9 ms | 3,3 ms |
| Schnelle Zoomfolge | 4 (3–6) | 0 (0–0) | 10,8 ms | 3,4 ms | 7 (6–8) | 0 (0–0) | 11,6 ms | 3,7 ms |
| Privater Speicher am Ende | 506 MB | 454 MB | – | – | 439 MB | 415 MB | – | – |

| | Zeitung: verpasst vorher | nachher | Arbeit vorher | nachher | Scan: verpasst vorher | nachher | Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 0 (0–0) | 0 (0–1) | 2,3 ms | 1,1 ms | 0 (0–0) | 0 (0–0) | 3,9 ms | 1,4 ms |
| Zoomstufen | 1 (0–2) | 0 (0–0) | 6,6 ms | 2,5 ms | 5 (3–7) | 0 (0–0) | 6,9 ms | 3,6 ms |
| Scrollen, 2,93 px/pt | 1 (0–1) | 0 (0–0) | 4,3 ms | 2,9 ms | 2 (2–3) | 0 (0–0) | 6,8 ms | 4,0 ms |
| Zoomen im Scrollen | 1 (1–2) | 0 (0–1) | 5,2 ms | 3,5 ms | 0 (0–1) | 0 (0–0) | 3,6 ms | 2,6 ms |
| Schnelle Zoomfolge | 5 (2–5) | 0 (0–0) | 6,8 ms | 3,1 ms | 3 (0–3) | 0 (0–0) | 5,5 ms | 2,0 ms |
| Privater Speicher am Ende | 900 MB | 572 MB | – | – | 517 MB | 533 MB | – | – |

Der Scan ist `commons-ladies-home-journal-1890`.

### Bis die Ansicht scharf ist

Derselbe Ablauf, Zoomschritte in eine neue Stufe, Median in ms:

| Schritt auf | `irs-p17-2023` vorher | nachher | text-100 vorher | nachher | Zeitung vorher | nachher | Scan vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| 141 % | 47 | 29 | 44 | 27 | 167 | 185 | 666 | 677 |
| 176 % | 49 | 37 | 44 | 20 | 195 | 211 | 916 | 920 |
| 220 % | 57 | 37 | 61 | 29 | 235 | 235 | 906 | 919 |
| 113 %, beim Scrollen | 36 | 29 | 29 | 16 | 218 | 247 | – | – |
| schnell: 141 % | 39 | 28 | 32 | 19 | 94 | 102 | – | – |
| schnell: 220 % | 55 | 35 | 64 | 31 | 193 | 202 | – | – |

„–“: Der nächste Schritt kam, bevor alles scharf war.

Bei Text gewinnt jeder Schritt. Bei der Zeitung und beim Scan bestimmt das Entpacken der Bilder die Zeit, daran ändert sich hier nichts. Das hat erst [bildseiten.md](bildseiten.md) beschleunigt, die Werte für beide Dateien sind dort neuer. **Etwas langsamer** ist die Zeitung: in den ersten beiden Schritten regelmäßig um 16 bis 18 ms, in der schnellen Folge um 8 bis 9 ms. Beim Zoomen im Scrollen sind es 29 ms, dort schwankte aber auch die alte Fassung zwischen zwei Messreihen von 209 bis 241 ms. Rund die Hälfte des Verlusts in den ersten Schritten erklärt der Segment-Heap. Der Rest ist vermutlich die Lage des Codes in der Programmdatei: Zwei Builds mit praktisch gleichem Code lagen bei derselben Messung ohne Fenster bis zu 25 ms auseinander.

### Viele Zoomschritte

`--bench-zoom` ist neu: 48 Zoomschritte, keine Stufe zweimal, 0,1 s Pause, sobald alles scharf ist. Je 3 Läufe, beim Scan 5. (Seine erste Reihe störte ein anderes Programm: Bilder mit 68 ms Abstand bei 1 ms Arbeit.)

| | `irs-p17-2023` vorher | nachher | text-100 vorher | nachher | Zeitung vorher | nachher | Scan vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- | --- | --- |
| Scharf, Schritt 1–12 | 70 ms | 25 ms | 69 ms | 22 ms | 111 ms | 100 ms | 663 ms | 655 ms |
| Scharf, Schritt 37–48 | 132 ms | 23 ms | 133 ms | 21 ms | 169 ms | 98 ms | 585 ms | 613 ms |
| Längster Schritt | 195 ms | 33 ms | 221 ms | 31 ms | 217 ms | 121 ms | 813 ms | 787 ms |
| Privater Speicher nach 12 | 613 MB | 487 MB | 571 MB | 416 MB | 895 MB | 621 MB | 840 MB | 481 MB |
| nach 48 | 1.266 MB | 525 MB | 1.118 MB | 449 MB | 1.875 MB | 656 MB | 1.276 MB | 502 MB |
| Bilder/s | 69,4 | 118,4 | 68,6 | 118,1 | 67,8 | 119,8 | 91,1 | 120,0 |
| Verpasste Bilder | 101 | 4 | 99 | 17 | 115 | 1 | 394 | 1 |
| Längste Arbeit | 44,2 ms | 4,6 ms | 48,7 ms | 5,7 ms | 61,3 ms | 4,3 ms | 62,4 ms | 4,7 ms |
| Meiste Texturen in einem Bild | 1.094 | 56 | 1.076 | 56 | 1.132 | 49 | 1.028 | 63 |

In den Werten stecken bis zu 256 MB Kacheln, die so gewollt sind. Die Bewertung hatte ohne Fenster und Grafiktreiber gemessen, ihre Zahlen (935 → 502 MB und 503 → 361 MB) sind deshalb niedriger.

Beim Scan ist die Ansicht in der zweiten Hälfte etwas später scharf als vorher. Das liegt nicht am Erneuern, ohne ist es genauso. Vorher waren so viele alte Stufen geschützt, dass kaum noch Vorrat gerendert wurde. Jetzt läuft beim nächsten Schritt manchmal noch eine Vorrats-Kachel, und eine solche dauert hier bis zu 300 ms.

Nachmessen:

```powershell
cargo run --release -p blatt-app --features bench -- --bench-zoom datei.pdf
```

### Rastern

Ohne Fenster, je Kachel mit 1024 Pixeln Kantenlänge einschließlich Zuschneiden, 6 Durchgänge:

| | mit Kopie | direkt | dazu ein Puffer für alle Kacheln |
| --- | --- | --- | --- |
| `irs-p17-2023`, ein Render-Thread | 9,2 ms | 7,9 ms | 7,7 ms |
| `irs-p17-2023`, drei | 3,9 ms | 3,5 ms | 3,3 ms |
| text-100, ein Render-Thread | 5,3 ms | 4,1 ms | 4,0 ms |
| text-100, drei | 2,3 ms | 1,8 ms | 1,7 ms |

Einen Puffer zu behalten ist nicht umgesetzt: Es brächte weitere 0,1 bis 0,3 ms, bräuchte aber einen zusätzlichen Parameter im `Renderer`-Trait und in allen Backends.

## Geprüft

- 1.593 Kacheln aus 95 Dateien des Corpus, vorher gegen nachher: Pixel für Pixel gleich (je bis zu 5 Seiten in drei Zoomstufen). Die übrigen 5 Dateien lehnt hayro in beiden Fassungen mit demselben Fehler ab.
- Bildschirmfotos vorher und nachher, mit OpenGL und mit dem Software-Renderer, vier Zoomstufen, jeweils am Anfang und nach dem Scrollen, einmal mit Miniaturen: alle 16 Paare gleich
- Pixeltest: 0 von 1.340 und 0 von 1.431 Bildern falsch
- `cargo test`, clippy mit und ohne `bench,pixel-check`, `cargo fmt`
- Weiße Bilder nach einem Zoomschritt gab es in keinem der 48 Schritte, vorher wie nachher.

Der helle Streifen am unteren Rand beim Software-Renderer (bekannt aus [oberflaeche.md](oberflaeche.md#bekannte-lücken)) erschien auf den ersten Fotos der alten Fassung und verschwand, sobald das Fenster ganz auf dem Bildschirm lag.

## Nicht geprüft

- Andere Rechner und Grafikkarten, Linux und macOS. Die Grenze von zwei Render-Kacheln je Bild und die Zahl 30 sind auf diesem Rechner gemessen.
- Ein Thread, der sich wirklich nicht starten lässt.
- Stundenlanges Lesen. Gemessen sind 48 Zoomschritte und die Abläufe oben.
