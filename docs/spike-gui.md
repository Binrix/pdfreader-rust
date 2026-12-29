# GUI-Spike: iced gegen Slint

Stand 21.12.2026 · iced 0.14.0 (wgpu) gegen Slint 1.19.1 (FemtoVG/OpenGL) · Release-Build · AMD Ryzen 5 2600X, Radeon RX 580, Monitor 2560×1440 mit **120 Hz**, Windows 11

## Ergebnis in Kürze

- **Beide scrollen mit 120 Hz.** 30 gerenderte Seiten, 8 s automatisches Scrollen mit 3.000 px/s: 120 fps, 99 % der Frames unter 10,5 ms, höchstens 1 % verpasste Frames.
- **Slint startet schneller**: erstes Frame nach 0,43 s statt 0,70 s, beim allerersten Start nach dem Build 0,77 s statt 3,6 s. Das 200-ms-Ziel verfehlen beide; die GPU-Initialisierung dominiert.
- **Slint braucht weniger Speicher**: 241 statt 309 MB Working Set bei denselben 30 Seiten (≈ 135 MB Pixeldaten).
- **Nur Slint ist barrierefrei.** Über UI Automation sieht ein Screenreader bei Slint Buttons, Text, Eingabefeld und Seitenbilder; bei iced nur Titelleiste und Fensterknöpfe. iced 0.14 hat keine AccessKit-Anbindung.
- **Texteingabe mit IME** unterstützen laut Quelltext beide (Vorschautext, Übernahme, Kandidatenfenster-Position); interaktiv nicht getestet.

**Empfehlung: Slint.** Barrierefreiheit ist im Konzept Pflicht, und Slint ist zusätzlich beim Start und beim Speicher vorn. Vor der Entscheidung die Lizenz prüfen (siehe unten).

## Aufbau

Zwei gleichwertige Prototypen unter `spikes/`, außerhalb des Workspace, weil jedes Toolkit gut 3 Minuten Release-Build und rund 500 Crates mitbringt. Nach der Entscheidung für Slint wurde der iced-Prototyp entfernt; er liegt in der Git-Historie (Commit `3629b30`, `spikes/gui-iced`). Seit dem 29. Dezember 2026 gilt das auch für den Slint-Prototyp (Commit `b46893c`, `spikes/gui-slint`).

- Werkzeugleiste mit zwei Buttons, Statustext und Suchfeld, darunter die Seiten in einer Scroll-Ansicht.
- Seiten rendert hayro auf einem Hintergrund-Thread als ganze Seiten bei Zoom 1,5 (893×1263 px); gemeinsamer Code in `spikes/shared/spike.rs`.
- `--bench 8` scrollt nach dem Rendern aller Seiten 8 s lang mit 3.000 px/s und misst jedes dargestellte Frame (iced: `window::frames`, Slint: Rendering-Notifier nach dem Zeichnen).

Messdatei: `text-100.pdf` aus `render-spike gen`, die ersten 30 Seiten.

Nachtrag aus Teil 2: Windows skaliert auf diesem Rechner mit 125 %. Beide Prototypen zeigten die Seiten in logischen Pixeln, also vom System um den Faktor 1,25 hochgezogen und leicht weich. Für den Vergleich der Toolkits ist das gleichwertig; der Kachel-Prototyp in [Teil 2](spike-gui-2.md) rendert in echter Bildschirmauflösung.

## Messung

Median aus drei Läufen:

| | iced (wgpu) | Slint (FemtoVG) |
|---|---:|---:|
| Bildrate beim Scrollen | 120,0 fps | 120,0 fps |
| Frame-Zeit p50 / p95 / p99 | 8,33 / 8,70 / 10,32 ms | 8,28 / 8,96 / 10,47 ms |
| längstes Frame | 16,7 ms (10,6–29,2) | 11,0 ms (10,8–20,8) |
| verpasste Frames | 1 von 960 (0–4) | 0 von 960 (0–10) |
| erstes Frame | 701 ms | 435 ms |
| erste Seite sichtbar | 712 ms | 531 ms |
| erster Start nach dem Build | 3.586 ms | 774 ms |
| Working Set / privat beim Scrollen | 309 / 396 MB | 241 / 293 MB |
| Binärgröße (mit hayro) | 19,8 MB | 21,3 MB |
| Crates im Build | 499 | 579 |
| Mindestversion Rust | 1.88 | 1.95 |

„Verpasst“ heißt: Ein Frame lag mehr als 1,5 Bildwechsel (12,5 ms) nach dem vorigen, der Bildschirm zeigte also mindestens einmal das alte Bild.

### Grafik-Backends und Startzeit (iced)

| Renderer | erstes Frame | Scrollen |
|---|---:|---:|
| wgpu, automatische Wahl | 683–694 ms | 120 fps |
| wgpu, DirectX 12 | 791 ms | 120 fps |
| wgpu, Vulkan | 520 ms | 120 fps |
| tiny-skia (CPU) | 144 ms | 30 fps, 99 % verpasst |

Der CPU-Renderer startet schnell, ist für 120 Hz bei Seitenbildern aber zu langsam. Slints Rendering-Notifier funktioniert nur mit GPU-Renderern; den Software-Renderer konnte ich deshalb nicht vergleichbar messen.

### Barrierefreiheit (UI Automation)

Abgefragt während des Scrollens, wie es ein Screenreader tut:

- **iced**: 6 Elemente – Titelleiste, Systemmenü, Minimieren, Maximieren, Schließen. Der Inhalt des Fensters existiert für Hilfstechnik nicht.
- **Slint**: 12 Elemente – zusätzlich Button „Zoom −“, Button „Zoom +“, Text „30 von 30 Seiten gerendert“, Eingabefeld, Seitenbilder.

## Abwägung

| | iced | Slint |
|---|---|---|
| Barrierefreiheit | fehlt | AccessKit, standardmäßig an |
| Start | 0,5–0,8 s (wgpu) | 0,43 s (OpenGL) |
| Architektur | Elm-Stil, alles in Rust | eigene Markup-Sprache `.slint`, Logik in Rust |
| Renderer | wgpu (Vulkan, DX12, Metal), CPU-Fallback | FemtoVG (OpenGL), Skia, Software |
| Lizenz | MIT | GPLv3, Royalty-free 2.0 oder kommerziell |

**Lizenz**: Slints Royalty-free-Lizenz erlaubt Desktop-Anwendungen ohne Gebühren, verlangt aber einen Hinweis auf Slint (etwa im „Über“-Dialog). Für ein MIT/Apache-lizenziertes Blatt ist das machbar, sollte aber vor der Festlegung gegen den aktuellen Lizenztext geprüft werden.

## Folgerungen

1. **Slint als GUI-Toolkit**, vorbehaltlich der Lizenzprüfung. Barrierefreiheit nachträglich in iced einzubauen wäre ein eigenes Projekt.
2. **Startziel neu fassen.** 200 ms bis zur ersten scharfen Seite sind mit GPU-Fenster nicht zu halten; realistisch sind ~0,5 s. Zu prüfen: Slints Skia-Renderer (D3D) beim Start, und ob das Fenster schon vor dem GPU-Kontext ein erstes Bild zeigen kann.
3. **Seiten-Cache mit Budget ist Pflicht.** 30 ganze Seiten belegen schon 240–310 MB; bei iced liegen die Pixel zusätzlich im CPU-Speicher.
4. **Nächster Schritt des GUI-Spikes**: Kacheln statt ganzer Seiten, Nachrendern während des Scrollens, Zoom – erst dann zeigt sich, ob die 120 Hz auch unter Last halten.

## Nachmessen

Der Prototyp ist seit dem 29. Dezember 2026 entfernt. Den Stand, mit dem gemessen wurde, holt dieser Befehl in einen eigenen Ordner; dort laufen auch die folgenden:

```powershell
git worktree add ../blatt-spikes b46893c
```

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

```powershell
cargo run --release --manifest-path spikes/gui-slint/Cargo.toml -- --bench 8
```

Weitere Optionen: `--speed 3000` (px/s), `--hz 120` (Bildwiederholrate des Monitors), `--pages 30`, `--scale 1.5`, eine eigene PDF als letztes Argument. Ohne `--bench` bleibt das Fenster offen und lässt sich von Hand bedienen. `SLINT_BACKEND` wählt den Renderer.

Den iced-Prototyp stellt `git checkout 3629b30 -- spikes/gui-iced` wieder her; dort wählt `ICED_PRESENT_MODE` bzw. `WGPU_BACKEND` den Grafikmodus.
