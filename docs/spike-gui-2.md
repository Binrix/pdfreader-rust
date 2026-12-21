# GUI-Spike, Teil 2: Slint mit Kacheln, Nachrendern und Zoom

Stand 21.12.2026 · Slint 1.19.1 (FemtoVG/OpenGL) mit hayro 0.10 · Release-Build · AMD Ryzen 5 2600X, Radeon RX 580, Monitor 2560×1440 mit **120 Hz** und 125 % Skalierung, Windows 11

Teil 1 (iced gegen Slint mit vorab gerenderten ganzen Seiten): [spike-gui.md](spike-gui.md)

## Ergebnis in Kürze

- **120 Hz halten auch unter Last.** Mit Rendern während des Scrollens bleiben 99 % der Frames unter 10–14 ms; verpasst werden 0–0,3 % der Frames bei 150 % Zoom und 0,6–2,7 % bei 293 %.
- **Kaum leere Flächen.** Bei 150 % war beim Scrollen mit 3.000 px/s nie eine sichtbare Kachel leer, auch nicht bei 30 extrem komplexen Vektorseiten. Bei 293 % zeigten 0,4 % (Text) bis 2,5 % (Vektor) der Frames kurz eine weiße Fläche.
- **Zoom reagiert sofort und schärft schnell nach.** Das erste Frame nach einem Zoomschritt kommt nach 1–7 ms (die alten Kacheln vergrößert), scharf ist die Ansicht nach im Mittel 42 ms (Text) bzw. 85 ms (Vektor).
- **Das Speicherbudget funktioniert.** Mit 48 MB statt 256 MB bleibt der Cache bei 51 MB, ohne dass Scrollen oder Zoomen spürbar leiden.
- **256-px-GPU-Kacheln schlagen 1024 px.** Größere GPU-Kacheln verursachen beim Hochladen Ruckler (5 % statt 0,6 % verpasste Frames bei 293 %).
- **Start**: Fenster nach 115 ms, erstes Frame nach 0,41 s, erste scharfe Seite nach 0,47–0,51 s.

**Folgerung:** Die Kombination aus Slint und hayro trägt. Die Architektur „1024-px-Render-Aufrufe, 256-px-GPU-Kacheln, zwei Render-Threads mit je zwei Raster-Threads, Cache mit Budget“ ist bestätigt.

## Aufbau

Zweites Programm im Slint-Prototyp: [`spikes/gui-slint/src/bin/tiles.rs`](../spikes/gui-slint/src/bin/tiles.rs).

- **Rendern**: hayro rendert auf zwei Worker-Threads (jeder mit eigenem Dokument und zwei Raster-Threads) in 1024-px-Aufrufen, in **echter Bildschirmauflösung** (Zoom × 1,25 Skalierung).
- **Anzeigen**: Jeder Aufruf wird in 256-px-GPU-Kacheln zerlegt, als einzelne Slint-Bilder in physischen Pixeln (`phx`) positioniert.
- **Auftragsliste**: Bei jeder Bewegung ersetzt die UI die Warteschlange durch die Kacheln im sichtbaren Bereich plus eine Bildschirmhöhe darüber und darunter, sichtbare zuerst, dann nach Abstand zur Mitte. Nicht mehr gebrauchte Aufträge verfallen, laufende werden zu Ende gerendert.
- **Zoom**: Die alten Kacheln werden sofort vergrößert gezeigt, die Mitte bleibt stehen; sobald alle sichtbaren Kacheln der neuen Stufe da sind, verschwinden die alten.
- **Cache**: Budget in MB; verworfen werden zuerst Kacheln alter Zoomstufen, dann die am weitesten von der Mitte entfernten, nie sichtbare.

`--bench` fährt ein festes Programm, sobald die erste Ansicht scharf ist:

1. **5 s Scrollen bei 150 %** mit 3.000 px/s, Kacheln entstehen währenddessen.
2. **Zoom**: drei Stufen hinein (150 → 188 → 234 → 293 %), drei zurück, je eine Sekunde Abstand.
3. **4 s Scrollen bei 293 %** mit 3.000 px/s.

Gemessen werden jedes dargestellte Frame, ob dabei eine sichtbare Kachel fehlte („unvollständig“), die Zeit bis zum ersten Frame und bis zur scharfen Ansicht nach jedem Zoomschritt, Render-Zeiten und Cache-Größe. Mit `--snapshot ORDNER` speichert der Prototyp zusätzlich fünf Fensterbilder (verzerrt dabei die Zeiten).

## Messung

Median aus drei Läufen, Standard-Einstellungen (2 Worker, 2 Raster-Threads, Budget 256 MB):

| | text-100 | vector-30 |
|---|---:|---:|
| Seiten | 100 Textseiten | 30 Seiten mit je 10.000 Rechtecken und 2.000 Linien |
| Render-Aufruf (1024 px) Ø / p95 | 5,9 / 9,5 ms | 18,9 / 40,2 ms |
| **Scrollen bei 150 %** | | |
| Bildrate, p99 | 119,7 fps, 10,3 ms | 120,0 fps, 9,9 ms |
| verpasste Frames | 0,3 % | 0 % |
| unvollständige Frames | 0 % | 0 % |
| **Scrollen bei 293 %** | | |
| Bildrate, p99 | 119,0 fps, 14,1 ms | 120,1 fps, 12,2 ms |
| verpasste Frames | 2,7 % | 0,6 % |
| unvollständige Frames | 0,4 % | 2,5 % |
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

### Varianten (vector-30, zwei Läufe je Variante)

| Variante | Scrollen 293 %: verpasst / unvollständig | Zoom scharf nach |
|---|---:|---:|
| Standard (2 Worker) | 0,6 % / 2,5 % | 85 ms |
| 4 Worker | 0,6–0,8 % / 1,0 % | 64 ms |
| 1024-px-GPU-Kacheln | 5,0–5,2 % / 1,5 % | 85 ms |
| Budget 48 MB (je ein Lauf) | 0,6 % / 2,1 % | 85 ms |

- **Mehr Worker** schärfen schneller nach und füllen beim schnellen Scrollen mehr Fläche, jeder einzelne Aufruf wird aber etwas langsamer (21 statt 19 ms), weil sich die Threads die sechs Kerne teilen.
- **1024-px-GPU-Kacheln** brauchen nur 60 statt 585 Slint-Bilder, aber das Hochladen einer 4-MB-Textur in einem Frame kostet sichtbar Zeit.
- **Knappes Budget**: Der Cache bleibt bei 51 MB (eine Kachel über der Grenze, bevor verworfen wird). Der Test scrollt nur vorwärts; Zurückscrollen über verworfene Bereiche würde dort neu rendern.

## Darstellung

Fensterbilder aus dem `--snapshot`-Lauf: Text in voller Bildschirmauflösung gestochen scharf, an den Grenzen der 256-px-Kacheln keine Nähte; direkt nach dem Zoom vergrößerte, weiche Kacheln, die nach dem Nachschärfen ersetzt sind; bei 293 % ist die Seite breiter als das Fenster und um die Mitte verankert.

## Folgerungen

1. **Architektur bestätigt**: 1024-px-Render-Aufrufe, 256-px-GPU-Kacheln, ein Dokument pro Render-Thread, Cache mit Budget. Für die App übernehmen.
2. **Vorausladen an die Bewegung koppeln.** Die festen ±1 Bildschirmhöhen reichen bei 293 % und teuren Seiten nicht ganz. Besser: in Scrollrichtung weiter vorausladen, abhängig von der Geschwindigkeit; dazu 3–4 Worker auf Rechnern mit genug Kernen.
3. **In Bildschirmauflösung rendern** – Teil 1 hat das versäumt; mit 125 % Skalierung war der Text dort sichtbar weicher.
4. **Budget 128–256 MB** reicht für Scrollen und Zoomen bei 2560×1440; 48 MB funktionieren auch, kosten aber beim Zurückscrollen Neurendern.
5. **Start bleibt das offene Thema**: rund 300 ms zwischen „Fenster erstellt“ und dem ersten Frame gehen in den OpenGL-Kontext. Nächster Schritt: Slints Skia-Renderer und Vorwärmen messen.

## Nachmessen

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

```powershell
cargo run --release --manifest-path spikes/gui-slint/Cargo.toml --bin tiles -- --bench target/spike/synthetic/vector-30.pdf
```

Optionen: `--workers 4`, `--raster-threads 2`, `--render-edge 1024`, `--gpu-edge 256`, `--budget-mb 256`, `--speed 3000`, `--hz 120`, `--snapshot ORDNER`. Ohne `--bench` bleibt das Fenster offen; Scrollen mit Mausrad, Zoom über die Buttons.
