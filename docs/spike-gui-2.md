# GUI-Spike, Teil 2: Slint mit Kacheln, Nachrendern und Zoom

Stand 21.12.2026 · Slint 1.19.1 (FemtoVG/OpenGL) mit hayro 0.10 · Release-Build · AMD Ryzen 5 2600X, Radeon RX 580, Monitor 2560×1440 mit **120 Hz** und 125 % Skalierung, Windows 11

Teil 1 (iced gegen Slint mit vorab gerenderten ganzen Seiten): [spike-gui.md](spike-gui.md)

## Ergebnis in Kürze

- **120 Hz halten auch unter Last.** Mit Rendern während des Scrollens bleiben 99 % der Frames unter 10–14 ms; verpasst werden 0–0,3 % der Frames bei 150 % Zoom und 0,6–2,7 % bei 293 %.
- **Beim Scrollen fehlt keine Kachel.** In keinem Lauf war während des Scrollens eine sichtbare Kachel leer – bei 150 % und 293 %, bei Text und bei 30 extrem komplexen Vektorseiten, auch mit nur einem Render-Thread. Weiße Flächen gibt es nur in den ersten ~90 ms nach einem Zoomwechsel, bis die neue Stufe scharf ist.
- **Zoom reagiert sofort und schärft schnell nach.** Das erste Frame nach einem Zoomschritt kommt nach 1–7 ms (die alten Kacheln vergrößert), scharf ist die Ansicht nach im Mittel 42 ms (Text) bzw. 85 ms (Vektor).
- **Vorausladen nach Richtung und Geschwindigkeit bringt nichts Messbares.** Das feste Fenster von einer Bildschirmhöhe in beide Richtungen reicht; die bewegungsabhängige Variante kostet 25 % mehr Render-Aufrufe ohne Gewinn (siehe unten).
- **Das Speicherbudget funktioniert.** Mit 48 MB statt 256 MB bleibt der Cache bei 51 MB, ohne dass Scrollen oder Zoomen spürbar leiden.
- **256-px-GPU-Kacheln schlagen 1024 px.** Größere GPU-Kacheln verursachen beim Hochladen Ruckler (5 % statt 0,6 % verpasste Frames bei 293 %).
- **Start**: Fenster nach 115 ms, erstes Frame nach 0,41 s, erste scharfe Seite nach 0,47–0,51 s.

**Folgerung:** Die Kombination aus Slint und hayro trägt. Die Architektur „1024-px-Render-Aufrufe, 256-px-GPU-Kacheln, zwei Render-Threads mit je zwei Raster-Threads, festes Vorausladen, Cache mit Budget“ ist bestätigt. Der Hebel für sichtbare Qualität ist das Nachschärfen nach dem Zoom, nicht das Vorausladen.

## Aufbau

Zweites Programm im Slint-Prototyp: `spikes/gui-slint/src/bin/tiles.rs`.

- **Rendern**: hayro rendert auf zwei Worker-Threads (jeder mit eigenem Dokument und zwei Raster-Threads) in 1024-px-Aufrufen, in **echter Bildschirmauflösung** (Zoom × 1,25 Skalierung).
- **Anzeigen**: Jeder Aufruf wird in 256-px-GPU-Kacheln zerlegt, als einzelne Slint-Bilder in physischen Pixeln (`phx`) positioniert.
- **Auftragsliste**: Bei jeder Bewegung ersetzt die UI die Warteschlange durch die Kacheln im sichtbaren Bereich plus Vorrat, sichtbare zuerst. Nicht mehr gebrauchte Aufträge verfallen, laufende werden zu Ende gerendert.
- **Vorausladen** (`--prefetch`):
  - `fixed` (Standard): eine Bildschirmhöhe darüber und darunter, nach Abstand zur Mitte.
  - `motion`: aus der geglätteten Scrollgeschwindigkeit (Zeitkonstante 100 ms) – in Fahrtrichtung eine Bildschirmhöhe plus die Strecke der nächsten 0,6 s (`--lookahead-s`), höchstens vier Bildschirmhöhen, dahinter eine halbe; Kacheln in Fahrtrichtung zuerst, nächstgelegene vorn. Unter 200 px/s wie `fixed`.
- **Zoom**: Die alten Kacheln werden sofort vergrößert gezeigt, die Mitte bleibt stehen; sobald alle sichtbaren Kacheln der neuen Stufe da sind, verschwinden die alten.
- **Cache**: Budget in MB; verworfen werden zuerst Kacheln alter Zoomstufen, dann die am weitesten von der Mitte entfernten, nie sichtbare.

`--bench` fährt ein festes Programm, sobald die erste Ansicht scharf ist (Geschwindigkeiten in physischen Pixeln; 3.000 px/s sind bei 125 % Skalierung 2.400 logische px/s):

1. **5 s Scrollen bei 150 %** mit 3.000 px/s, Kacheln entstehen währenddessen.
2. **Zoom**: drei Stufen hinein (150 → 188 → 234 → 293 %), drei zurück, je eine Sekunde Abstand.
3. **4 s Scrollen bei 293 %** mit 3.000 px/s, direkt nach dem Wechsel auf 293 %.
4. **2,5 s schnelles Scrollen bei 150 %** mit 6.000 px/s, direkt nach dem Wechsel zurück auf 150 %.

Gemessen werden jedes dargestellte Frame, ob dabei eine sichtbare Kachel fehlte, die Zeit bis zum ersten Frame und bis zur scharfen Ansicht nach jedem Zoomschritt, Render-Zeiten und Cache-Größe. Fehlende Kacheln zählen getrennt: als **Anlauf**, bis eine Phase zum ersten Mal vollständig ist (Nachschärfen nach dem Zoomwechsel), und danach als **Lücke** (Vorausladen zu langsam). Mit `--snapshot ORDNER` speichert der Prototyp zusätzlich fünf Fensterbilder (verzerrt dabei die Zeiten).

## Messung

Median aus drei Läufen, Standard-Einstellungen (2 Worker, 2 Raster-Threads, Budget 256 MB, festes Vorausladen):

| | text-100 | vector-30 |
|---|---:|---:|
| Seiten | 100 Textseiten | 30 Seiten mit je 10.000 Rechtecken und 2.000 Linien |
| Render-Aufruf (1024 px) Ø / p95 | 5,9 / 9,5 ms | 18,9 / 40,2 ms |
| **Scrollen bei 150 %** | | |
| Bildrate, p99 | 119,7 fps, 10,3 ms | 120,0 fps, 9,9 ms |
| verpasste Frames | 0,3 % | 0 % |
| Lücken beim Scrollen | 0 | 0 |
| **Scrollen bei 293 %** | | |
| Bildrate, p99 | 119,0 fps, 14,1 ms | 120,1 fps, 12,2 ms |
| verpasste Frames | 2,7 % | 0,6 % |
| Anlauf nach dem Zoomwechsel | 2–3 Frames | 10–12 Frames |
| Lücken beim Scrollen | 0 | 0 |
| **Zoom** | | |
| erstes Frame nach dem Schritt | 2–7 ms | 1–6 ms |
| scharf nach (Mittel, Spanne) | 42 ms (32–54) | 85 ms (53–108) |
| **Speicher** | | |
| Cache-Spitze | 136 MB | 128 MB |
| GPU-Kacheln gleichzeitig | 621 | 585 |
| Working Set / privat | 157 / 290 MB | 174 / 309 MB |
| **Start** | | |
| Fenster erstellt | 115 ms | 121 ms |
| erstes Frame | 411 ms | 415 ms |
| erste scharfe Seite | 473 ms | 505 ms |

Korrektur: Eine erste Fassung dieses Protokolls zählte Anlauf und Lücken zusammen und meldete 0,4–2,5 % „weiße Frames beim Scrollen bei 293 %“. Die getrennte Zählung zeigt, dass alle diese Frames in den Anlauf nach dem Zoomwechsel fielen.

### Varianten (vector-30, zwei Läufe je Variante)

| Variante | Scrollen 293 %: verpasste Frames | Anlauf nach Zoom | Zoom scharf nach |
|---|---:|---:|---:|
| Standard (2 Worker) | 0,6 % | 10–12 Frames | 85 ms |
| 4 Worker | 0,6–0,8 % | 5 Frames | 64 ms |
| 1024-px-GPU-Kacheln | 5,0–5,2 % | 7 Frames | 85 ms |
| Budget 48 MB (je ein Lauf) | 0,6 % | 10 Frames | 85 ms |

- **Mehr Worker** schärfen nach dem Zoom schneller nach; jeder einzelne Aufruf wird aber etwas langsamer (21 statt 19 ms), weil sich die Threads die sechs Kerne teilen.
- **1024-px-GPU-Kacheln** brauchen nur 60 statt 585 Slint-Bilder, aber das Hochladen einer 4-MB-Textur in einem Frame kostet sichtbar Zeit.
- **Knappes Budget**: Der Cache bleibt bei 51 MB (eine Kachel über der Grenze, bevor verworfen wird). Der Test scrollt nur vorwärts; Zurückscrollen über verworfene Bereiche würde dort neu rendern.

### Vorausladen nach Richtung und Geschwindigkeit

`fixed` gegen `motion` mit getrennter Zählung von Anlauf und Lücken. „Unter Druck“ heißt: ein Render-Thread, ein Raster-Thread, doppelte Geschwindigkeit (6.000 px/s, schnelle Phase 12.000 px/s) – grob ein schwacher Laptop.

| vector-30 | fixed | motion |
|---|---:|---:|
| Standard: Lücken in allen Scroll-Phasen | 0 | 0 |
| Standard: Render-Aufrufe je Lauf | 211 | 265 |
| unter Druck: Lücken bei 150 % und 293 % | 0 | 0 |
| unter Druck: schnelle Phase (12.000 px/s) | nie vollständig | nie vollständig |
| unter Druck: Render-Aufrufe je Lauf | 255 | 305 |
| text-100 (ein Lauf): Lücken / Render-Aufrufe | 0 / 216 | 0 / 269 |

- Das feste Fenster gibt bei 3.000–6.000 px/s genug Vorlauf, weil eine Zeile 1024-px-Kacheln schneller fertig ist, als der Bildschirm eine Bildschirmhöhe weiterscrollt.
- Bei 12.000 px/s mit einem Render-Thread reicht die **Renderleistung** nicht: Es kommen mehr neue Kacheln in Sicht, als ein Thread rendern kann. Weiter vorauszuladen hilft dann nicht, es verteilt die knappe Leistung nur auf mehr Kacheln.
- Die bewegungsabhängige Variante rendert 20–25 % mehr, weil sie weiter vorausgreift. Standard ist deshalb wieder `fixed`; `motion` bleibt als Option für spätere Messungen auf schwächeren Rechnern.

## Darstellung

Fensterbilder aus dem `--snapshot`-Lauf: Text in voller Bildschirmauflösung gestochen scharf, an den Grenzen der 256-px-Kacheln keine Nähte; direkt nach dem Zoom vergrößerte, weiche Kacheln, die nach dem Nachschärfen ersetzt sind; bei 293 % ist die Seite breiter als das Fenster und um die Mitte verankert.

## Folgerungen

1. **Architektur bestätigt**: 1024-px-Render-Aufrufe, 256-px-GPU-Kacheln, ein Dokument pro Render-Thread, festes Vorausladen von einer Bildschirmhöhe, Cache mit Budget. Für die App übernehmen.
2. **Das Nachschärfen nach dem Zoom verbessern** statt das Vorausladen: Dort entstehen die einzigen sichtbaren Lücken (50–110 ms). Ansätze: mehr Render-Threads, solange der Rechner Kerne frei hat (4 Worker: 64 statt 85 ms); die Zoomstufe beim Gesten-Zoom vorausahnen; zuerst eine niedrige Auflösung der neuen Stufe zeigen.
3. **Renderleistung an die Hardware koppeln**: Zahl der Worker nach verfügbaren Kernen wählen. Auf schwachen Rechnern gilt bei extrem schnellem Scrollen: lieber vorübergehend eine gröbere Stufe zeigen als leere Flächen.
4. **In Bildschirmauflösung rendern** – Teil 1 hat das versäumt; mit 125 % Skalierung war der Text dort sichtbar weicher.
5. **Budget 128–256 MB** reicht für Scrollen und Zoomen bei 2560×1440; 48 MB funktionieren auch, kosten aber beim Zurückscrollen Neurendern.
6. **Start bleibt ein offenes Thema**: rund 300 ms zwischen „Fenster erstellt“ und dem ersten Frame gehen in den OpenGL-Kontext. Nächster Schritt: Slints Skia-Renderer und Vorwärmen messen.

## Nachmessen

Der Prototyp ist seit dem 29. Dezember 2026 entfernt. Den Stand, mit dem gemessen wurde, holt dieser Befehl in einen eigenen Ordner; dort laufen auch die folgenden:

```powershell
git worktree add ../blatt-spikes b46893c
```

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

```powershell
cargo run --release --manifest-path spikes/gui-slint/Cargo.toml --bin tiles -- --bench target/spike/synthetic/vector-30.pdf
```

```powershell
cargo run --release --manifest-path spikes/gui-slint/Cargo.toml --bin tiles -- --bench --prefetch motion --workers 1 --raster-threads 1 --speed 6000 target/spike/synthetic/vector-30.pdf
```

Optionen: `--prefetch fixed|motion`, `--lookahead-s 0.6`, `--workers 4`, `--raster-threads 2`, `--render-edge 1024`, `--gpu-edge 256`, `--budget-mb 256`, `--speed 3000`, `--hz 120`, `--snapshot ORDNER`. Ohne `--bench` bleibt das Fenster offen; Scrollen mit Mausrad, Zoom über die Buttons.
