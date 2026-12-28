# Schneller Start: eigene Kopie von FemtoVG

Stand: 22. Dezember 2026. Umgesetzt sind die Vorschläge 1 und 4 aus der Bewertung des Viewer-Kerns.

Kurzfassung: Das erste scharfe Bild steht nach 251 statt 419 ms, beim allerersten Start einer neuen Programmversion nach 328 statt 721 ms. Nebenbei sinkt der Arbeitsspeicher um 17 MB, und beim Zoomen fallen weniger Bilder aus.

## Was sich geändert hat

FemtoVG, die Zeichenbibliothek unter Slint, liegt jetzt als Quelltext in `vendor/femtovg`. Es ist die Version 0.28.0 mit vier Commits, die FemtoVG selbst inzwischen aufgenommen hat. Herkunft, Vergleich mit dem Original und Ablaufdatum der Kopie stehen in [vendor/README.md](../vendor/README.md).

- **Shader bei Bedarf:** Beim Start entstehen 3 statt 27 Shader-Programme, jedes weitere in dem Bild, das es zuerst braucht.
- **Texturen ohne Nullen:** Ein neues Bild wird gleich mit seinen Pixeln angelegt. Vorher lud FemtoVG erst einen Puffer voller Nullen hoch und danach die Pixel. Bilder, die leer entstehen, beginnen weiter mit Nullen, sie zeigen also nie fremden Speicher. Slint legt so nur Zwischenbilder für Schatten, Ebenen und Ähnliches an.

## Wenn der Treiber ein Programm ablehnt

**Vorher** stürzte Blatt ab: Slint 1.19.1 fängt Fehler von FemtoVG beim Start nicht ab (`unwrap` in `i-slint-renderer-femtovg`, `opengl.rs`). Auf den Software-Renderer weicht Slint nur aus, wenn OpenGL 2.0 ganz fehlt. Daran hat sich nichts geändert.

**Jetzt** gilt:

- Die drei Programme vom Start verhalten sich wie vorher.
- Scheitert ein späteres, lässt FemtoVG genau die Teile weg, die es gezeichnet hätte, und versucht es nicht noch einmal. Falsche Pixel entstehen nicht.
- FemtoVG meldet das nur über `log`. `blatt-app/src/driver.rs` hört dort zu, schreibt den Fehler auf stderr und zeigt einmal einen Dialog des Systems mit dem Hinweis auf `SLINT_BACKEND=winit-software`.

Geprüft mit einer Wegwerf-Variante, in der erst das Programm für Bilder und dann das für einfarbige Flächen und Schrift absichtlich scheitert: Das Fenster blieb bedienbar, der Dialog erschien.

## Welche Programme wann entstehen

Mit einer Wegwerf-Variante protokolliert, die jedes später gebaute Programm meldet. Bedient wurden Scrollen, Zoomen, Gliederung, Miniaturen, Suche mit Treffern, Tooltips, Menü, Über-Dialog, Fehlermeldung und das leere Fenster.

| Programm | wann | Dauer | beim ersten Start einer neuen Version |
| --- | --- | --- | --- |
| zwei Verläufe, Farbe mit Ausschnitt | Start | – | – |
| Farbe, Schrift, Bild | erstes Bild | je 8–11 ms | je 17–20 ms |
| durchscheinende Ebene (`TextureCopyUnclipped`) | Öffnen der Suche, weil die Pfeile dort ausgegraut sind; ohne Dokument schon im ersten Bild | 8 ms | 17–20 ms |

Mehr entsteht nicht, die übrigen 20 Programme braucht Blatt nie. Beim Öffnen der Suche fehlen also einmal je Programmstart ein bis zwei Bilder, während sich nichts bewegt. Das fällt in einem stehenden Bild nicht auf, deshalb wird dieses Programm nicht vorab gebaut. Kommen einmal Verläufe oder weiche Schatten in die Oberfläche, gehört diese Tabelle neu geprüft.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, Release-Build mit LTO. „Vorher“ ist `b2d28f4`. Beide Programme liefen abwechselnd, der Bildschirm war an, die übrige Last höchstens 28 %. Angegeben ist der Median, in Klammern kleinster und größter Wert.

### Start

`--startup`, je 9 Läufe nach einem verworfenen, Fenster mit 1250×1125 Pixeln:

| | text-100 vorher | nachher | `irs-p17-2023` vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, bereits scharf | 419 ms (395–427) | 251 ms (231–262) | 414 ms (405–421) | 245 ms (240–260) |
| Fenster sichtbar | 468 ms (450–489) | 308 ms (268–312) | 460 ms (451–484) | 298 ms (293–314) |
| Arbeitsspeicher | 131 MB (130–133) | 114 MB (113–115) | 155 MB (155–156) | 138 MB (138–139) |
| Privater Speicher | 139 MB (139–141) | 128 MB (127–129) | 162 MB (162–163) | 151 MB (151–152) |

Erster Start einer Programmdatei, die der Grafiktreiber noch nicht kennt, text-100, je 4 Läufe: 721 ms (712–750) vorher, 328 ms (319–338) nachher. Dafür bekam jeder Lauf eine Kopie der Datei mit anderem Namen und angehängten Zufallsbytes. Dass der Treiber sie wirklich nicht kannte, zeigt der zweite Start derselben Kopie mit 414–447 und 249–263 ms.

### Bildrate

`--bench`, je 3 Läufe, maximiertes Fenster. „Verpasst“ sind Bilder über 12,5 ms, „Arbeit“ ist die längste Rechenzeit des UI-Threads für ein Bild (Zeile `WORK`).

| `irs-p17-2023` | Bilder/s vorher | nachher | verpasst vorher | nachher | Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 120,0 | 120,1 | 0 (0–1) | 0 (0–0) | 3,1 ms | 2,7 ms |
| Zoomstufen | 118,7 | 119,6 | 10 (6–11) | 6 (5–7) | 17,4 ms | 11,5 ms |
| Scrollen, 2,93 px/pt | 120,0 | 120,0 | 2 (2–2) | 1 (0–1) | 5,3 ms | 4,1 ms |
| Schnelles Scrollen | 119,1 | 120,0 | 3 (3–3) | 1 (1–2) | 13,9 ms | 12,1 ms |
| Schnelle Zoomfolge | 118,0 | 119,3 | 10 (5–12) | 6 (5–7) | 11,6 ms | 10,3 ms |

| text-100 | Bilder/s vorher | nachher | verpasst vorher | nachher | Arbeit vorher | nachher |
| --- | --- | --- | --- | --- | --- | --- |
| Scrollen, 1,5 px/pt | 120,1 | 120,0 | 0 (0–0) | 0 (0–3) | 2,3 ms | 2,5 ms |
| Zoomstufen | 118,3 | 119,5 | 11 (9–13) | 6 (6–8) | 16,4 ms | 16,0 ms |
| Scrollen, 2,93 px/pt | 119,8 | 120,0 | 3 (3–4) | 1 (1–2) | 5,4 ms | 4,6 ms |
| Schnelles Scrollen | 119,1 | 119,6 | 2 (2–3) | 2 (2–2) | 15,3 ms | 13,9 ms |
| Schnelle Zoomfolge | 118,1 | 118,8 | 8 (5–10) | 6 (5–7) | 10,5 ms | 11,1 ms |

Am Ende belegt der Prozess 459 statt 477 MB (`irs-p17-2023`) und 395 statt 412 MB (text-100).

Nachmessen:

```powershell
cargo run --release -p blatt-app --features bench -- --startup datei.pdf
```

## Geprüft

- Bildschirmfotos vorher und nachher Pixel für Pixel gleich: Start, Gliederung, Suche, nächster Treffer, Vergrößern, ganze Seite, ebenso mit dem Software-Renderer (dort Gliederung und Suche)
- Dunkler Modus auf diesen Fotos; heller Modus mit Miniaturen und Suche in einem Debug-Build angesehen
- Pixeltest, `cargo test`, clippy mit und ohne `bench,pixel-check`, `cargo fmt`

## Nicht geprüft

- Andere Grafikkarten und Treiber, Linux und macOS. Auf langsameren Treibern spart der Start mehr, dafür dauert auch das Öffnen der Suche beim ersten Mal länger.
- Ein Treiber, der wirklich ein Programm ablehnt; der Fehler war nachgestellt.
- Die Tests von FemtoVG selbst. Sie fehlen in der Kopie, die Änderungen sind dort aber zeichengleich mit denen im Original.
