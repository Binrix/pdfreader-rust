# GUI-Spike, Teil 3: Start und Nachschärfen nach dem Zoom

Stand 21.12.2026 · Slint 1.19.1 mit hayro 0.10 · Release-Build · AMD Ryzen 5 2600X (6 Kerne), Radeon RX 580, Monitor 2560×1440 mit **120 Hz** und 125 % Skalierung, Windows 11

Teil 1 (iced gegen Slint): [spike-gui.md](spike-gui.md) · Teil 2 (Kacheln, Nachrendern, Zoom): [spike-gui-2.md](spike-gui-2.md)

## Ergebnis in Kürze

- **Das Ziel von 600 ms ist erreicht.** Mit „erste Seite zuerst“ ist die Seite bereits im ersten Bild scharf. Mit FemtoVG ist das Fenster nach **0,42 s** samt scharfer Seite sichtbar (Teil 2: scharf erst nach 0,47–0,51 s), mit Skia-OpenGL nach **0,27 s**.
- **Skia-OpenGL startet am schnellsten unter den GPU-Renderern.** Das erste Bild entsteht nach 237 ms statt 385 ms wie bei FemtoVG. Skia-OpenGL hält 120 Hz genauso und braucht etwas weniger Speicher, macht die Binärdatei aber 11 MB größer und lädt beim Bauen vorkompilierte Skia-Bibliotheken herunter.
- **FemtoVG verliert 90 ms an eine OpenGL-Prüfung**, die Slint unter Windows vor dem Fenster ausführt. `BackendSelector::require_opengl()` überspringt sie, und das erste Bild kommt dann nach 361 ms. Der Preis: Fehlt OpenGL 2.0, weicht Slint nicht mehr auf einen anderen Renderer aus.
- **Die Software-Renderer starten in 70–85 ms, halten aber keine 120 Hz.** Im kleinen Fenster und bei 150 % reicht es noch. Bei Vollbild und 293 % füllen Kacheln jedes Pixel; dann fällt die Bildrate auf 76–84 fps (18–70 % verpasste Bilder).
- **Nach dem Zoom gibt es keine weißen Flächen.** In keinem Lauf mit 256 MB Budget war nach einem Zoom ein Punkt der Ansicht weiß. Die „weißen Bilder“ aus Teil 2 waren unscharfe, vergrößerte Kacheln, keine leeren Flächen. Weiß wird es erst, wenn das Budget die alten Zoomstufen verdrängt (48 MB: bis 19 % der Fläche); eine grobe Seitenstufe beseitigt das vollständig.
- **Was das Nachschärfen beschleunigt:** vier Raster-Threads für sichtbare Kacheln und ein dritter Render-Thread. Zusammen sinkt die Zeit bis zur scharfen Ansicht bei Vektorseiten von 77 auf 56 ms, bei schneller Zoomfolge von 73 auf 48 ms. Die Mitte zuerst zu rendern macht die Bildmitte 11–34 ms früher scharf.
- **Laufende Prefetch-Aufträge abzubrechen bringt nichts.** Beim Zoom lief praktisch nie noch ein veralteter Auftrag (im Mittel 0–0,3), und der erste Auftrag der neuen Stufe startete sofort (0 ms Wartezeit).
- **Die 120 Hz halten.** Keine der Maßnahmen verschlechtert das Scrollen. Während des Nachschärfens fallen 1–2 % der Bilder aus, bei schneller Zoomfolge 2–3 %; das liegt am Zeichnen in Slint, nicht an der Zoom-Logik (unter 0,5 ms je Zoomschritt).

**Empfehlung für `blatt-app`:** Skia mit OpenGL zuerst (Rückfall auf D3D und Software bleibt erhalten); erste Seite rendern, solange der GPU-Kontext entsteht; drei Render-Threads, vier Raster-Threads für sichtbare Kacheln, einer für den Rest; sichtbare Kacheln von der Mitte aus; grobe Seitenbilder als Rückfallebene. Kein Abbruch laufender Aufträge nötig.

**Entscheidung (22.12.2026):** `blatt-app` nutzt FemtoVG ohne `require_opengl()`, weil Skia beim Build vorkompilierte Bibliotheken von GitHub lädt. Die übrigen Empfehlungen gelten unverändert.

## Aufbau

Weiter im Programm `spikes/gui-slint/src/bin/tiles.rs` aus Teil 2, mit diesen Erweiterungen:

- **Startreihenfolge** (`--start`):
  - `serial`: wie in Teil 2. Das Programm öffnet zuerst das Dokument, liest die Seitengrößen, erstellt dann das Fenster und erst danach fragt die UI Kacheln an.
  - `async`: Das Fenster entsteht sofort. Die Render-Threads öffnen das Dokument parallel; der erste meldet die Seitengrößen.
  - `eager` (neuer Standard): wie `async`, und der erste Render-Thread stellt sofort alle Kacheln der ersten Seite in die Warteschlange, bevor das Fenster eine Größe hat. Die Bildschirmskalierung stammt aus dem letzten Lauf (in der App: mit der Fenstergeometrie gespeichert).
- **Ergebnisse über einen Kanal**: Die Render-Threads schicken Kacheln in einen Kanal; die UI holt sie ab (a) bei jeder Lieferung, (b) direkt vor `run()` und (c) im `BeforeRendering` des ersten Bildes. Slint zeichnet das erste Bild in das noch verborgene Fenster, bevor irgendein Ereignis verarbeitet wird – nur so landet eine während der GPU-Initialisierung fertig gewordene Seite im ersten Bild.
- **Renderer**: Feature `skia` für Skia (OpenGL, wgpu/D3D12, Software); `--require-gl` fordert Desktop-OpenGL an und überspringt damit Slints OpenGL-Prüfung.
- **Nachschärfen**:
  - `--order center|scan`: sichtbare Kacheln von der Mitte aus (Standard, schon in Teil 2) oder zeilenweise von oben links.
  - `--coarse ZOOM`: ein ganzes Seitenbild in niedriger Auflösung (0,5 = 50 % Zoom) unter den Kacheln; für sichtbare Seiten vor allen anderen Aufträgen.
  - `--visible-raster N`: eigene Raster-Thread-Zahl für sichtbare Kacheln. Jeder Render-Thread öffnet dafür ein zweites Dokument mit N Raster-Threads.
  - Abbruch: Die Warteschlange verwirft beim Zoom wie bisher alle wartenden Aufträge. Laufende Aufrufe kann hayro 0.10 nicht unterbrechen; gemessen wird deshalb, wie viele beim Zoom noch liefen und wie lange der erste Auftrag der neuen Stufe warten musste – das ist die Obergrenze dessen, was ein Abbruch bringen könnte.
- **Benchmark**: dieselben Phasen wie in Teil 2 (5 s Scrollen bei 150 %, drei Zoomstufen hinein und hinaus im Sekundenabstand, Sprung auf 293 %, 4 s Scrollen bei 293 %, 2,5 s schnelles Scrollen bei 150 % mit Zoomwechsel direkt nach dem Scrollen). Neu ist eine fünfte Phase „schnelle Zoomfolge“: drei Stufen hinein und drei hinaus im Abstand von 120 ms, wie bei Mausrad oder Pinch-Geste. Im Benchmark wird jedes Bild neu gezeichnet, damit verpasste Bilder auch während des Nachschärfens messbar sind.

## Methode

- **Start** (`--startup`): Das Programm beendet sich, sobald die Ansicht zum ersten Mal scharf ist. Je Konfiguration ein verworfener Lauf (Dateicache, Virenprüfung neuer Binärdateien) und 7 gezählte Läufe. Angegeben sind Median und Spanne.
  - *Komponente*: `MainWindow::new()` ist zurück (in Teil 2 „Fenster erstellt“).
  - *erstes Bild*: das erste fertig gezeichnete Bild (Rendering-Notifier `AfterRendering`); Slint zeichnet es in das noch unsichtbare Fenster.
  - *sichtbar*: das erste winit-Ereignis nach diesem Bild; Slint macht das Fenster direkt nach dem ersten Bild sichtbar.
  - *scharf*: das erste Bild, in dem alle sichtbaren Kacheln der Startstufe vorhanden sind.
  - *Speicher*: Working Set und private Bytes in diesem Moment (`memory-stats`).
- **Bildzeiten ohne Notifier**: Skia ruft den Rendering-Notifier nur mit OpenGL auf, der Software-Renderer gar nicht. Dort zählt `--frame-hook` jedes `RedrawRequested` und nimmt die Zeit im nächsten Durchlauf der Ereignisschleife, also nach dem Darstellen. Das vorab gezeichnete erste Bild erfasst diese Methode nicht, sie liefert daher ungefähr „sichtbar“. Abgleich mit FemtoVG: Notifier 385 ms erstes Bild / 429 ms sichtbar, Hook 417 ms.
- **Zoom**: 3 Läufe je Variante plus ein verworfener. Bei jedem Bild prüft das Programm ein Raster von 32×18 Punkten über der Ansicht: scharf (Kachel der aktuellen Stufe), unscharf (alte Stufe vergrößert oder grobes Seitenbild) oder weiß. Je Zoomschritt:
  - *Mitte scharf*: der Punkt in der Bildmitte ist scharf;
  - *scharf*: alle sichtbaren Kacheln der neuen Stufe sind da (wie „scharf nach“ in Teil 2);
  - *weiß*: Bilder mit weißen Punkten und ihr größter Anteil;
  - *laufend / Wartezeit*: veraltete Render-Aufrufe beim Zoom und Zeit bis zum Start des ersten Aufrufs der neuen Stufe.

  Angegeben ist der Median der drei Läufe über den Mittelwert der sechs regulären Zoomschritte, in Klammern die Spanne der Läufe.
- **Fenster**: Standard 1000×900 logische Pixel (1250×1125 physisch). „Großes Fenster“: 2040×1100 (2550×1375 physisch), fast der ganze Bildschirm.
- **Dateien** aus `render-spike gen`: `text-100.pdf` (100 Textseiten) und `vector-30.pdf` (30 Seiten mit je 10.000 Rechtecken und 2.000 Linien).
- **Ruhiger Rechner**: Eine erste Messreihe lief, während ein Spiel die GPU belegte; dort lagen die Startzeiten 3–4-mal höher. Sie ist verworfen, alle Zahlen hier stammen aus Läufen ohne andere Last (CPU-Last vorher 2 %).

## Start

### Renderer (text-100, `eager`, dieselbe Binärdatei mit Skia)

| Renderer | Komponente | erstes Bild | sichtbar | scharf | Working Set / privat |
|---|---:|---:|---:|---:|---:|
| FemtoVG (OpenGL) | 98 ms | 385 (379–399) ms | 429 (414–437) ms | 385 ms | 123 / 132 MB |
| FemtoVG, `require_opengl()` | 9 ms | 361 (358–364) ms | 397 (396–400) ms | 361 ms | 100 / 111 MB |
| Skia, OpenGL | 8 ms | **237 (236–241) ms** | **272 (267–278) ms** | 237 ms | 107 / 123 MB |
| Skia, wgpu (D3D12)¹ | 8 ms | – | 327 (323–330) ms | 325 ms | 166 / 241 MB |
| Skia, Software¹ | 9 ms | – | 80 (76–108) ms | 78 ms | 45 / 25 MB |
| Slint-Software¹ | 8 ms | – | 70 (69–73) ms | 68 ms | 44 / 25 MB |

¹ ohne Rendering-Notifier, Zeiten über `--frame-hook` (siehe Methode).

- **Zwischen Komponente und erstem Bild** liegen bei den GPU-Renderern 230–350 ms: Fenster anlegen, GPU-Kontext, Shader, erstes Zeichnen. Das läuft auf dem UI-Thread und lässt sich nicht parallelisieren; winit legt Fenster erst an, wenn die Ereignisschleife läuft.
- **FemtoVG** ruft unter Windows bei `MainWindow::new()` zusätzlich `glprobe` auf: ein verstecktes Fenster mit eigenem OpenGL-Kontext, um bei fehlendem OpenGL 2.0 auf einen anderen Renderer ausweichen zu können. Das kostet 90 ms. `require_opengl()` überspringt die Prüfung, spart aber nur 24 ms beim ersten Bild, weil ein Teil der Treiber-Initialisierung dann beim echten Kontext anfällt.
- **Skia mit OpenGL** ist beim ersten Bild 150 ms schneller als FemtoVG: 90 ms entfallen auf die fehlende OpenGL-Prüfung, 60 ms auf Kontext und erstes Zeichnen. Skia wählt ohne ausdrückliche Vorgabe mit dem Feature `renderer-skia-opengl` zuerst OpenGL, dann wgpu, dann Software – der Rückfall bleibt also erhalten.
- **Skia mit wgpu** ist langsamer als mit OpenGL und braucht den meisten Speicher (241 MB privat).
- **Fenster sichtbar** wird es 30–45 ms nach dem ersten Bild (`ShowWindow` und erste Komposition durch Windows). Das ist bei allen GPU-Renderern gleich.
- **Schriften** muss die App nicht selbst vorwärmen: Slint lädt die Schriftensammlung beim Wählen des Backends bereits auf einem Hintergrund-Thread (`font_collection::prefetch`). Die Software-Renderer brauchen für Fenster, Schriften und erstes Bild zusammen nur 60–70 ms, Schriften sind also kein Hebel.

### Startreihenfolge

FemtoVG ohne Skia in der Binärdatei, außer wo angegeben:

| | serial (Teil 2) | async | **eager** | eager + `require_opengl` | eager, Skia-OpenGL |
|---|---:|---:|---:|---:|---:|
| **text-100** | | | | | |
| erstes Bild | 382 ms | 388 ms | 383 ms | 361 ms | 236 ms |
| sichtbar | 413 ms | 422 ms | 419 ms | 390 ms | 262 ms |
| erste Seite scharf | 440 (432–447) ms | 435 (431–441) ms | **383 (378–388) ms** | 361 (358–365) ms | **236 (226–251) ms** |
| **vector-30** | | | | | |
| erstes Bild | 386 ms | 391 ms | 389 ms | 366 ms | 238 ms |
| sichtbar | 416 ms | 427 ms | 426 ms | 398 ms | 269 ms |
| erste Seite scharf | 495 (490–505) ms | 446 (440–463) ms | **389 (385–392) ms** | 366 (360–370) ms | **238 (235–243) ms** |

- Bei `serial` und `async` ist das Fenster zuerst mit leeren Seiten sichtbar; scharf wird es 20–80 ms später (Skia-OpenGL mit `serial` auf vector-30: sichtbar nach 268 ms, scharf nach 346 ms).
- Mit `eager` ist die erste Seite schon im ersten Bild scharf. Die erste Seite rendert während der 230–350 ms, die der GPU-Kontext braucht; hayro braucht für das Öffnen 2–8 ms und für die vier Aufrufe der ersten Seite 10–90 ms.
- `async` allein bringt kaum etwas: Das Dokument ist in 2–8 ms offen, die gesparte Zeit verschwindet neben dem GPU-Kontext.
- Dabei aufgefallen und behoben: Solange das Fenster noch keine Größe hat, ist der sichtbare Bereich leer; die erste Planung darf dann die Warteschlange nicht ersetzen, sonst verwirft sie die vorab angestellte erste Seite.
- Eine grobe Seitenstufe beim Start (`--coarse 0.5`) ändert nichts (383–389 ms), weil die scharfe Seite ohnehin rechtzeitig fertig ist.
- Speicher beim ersten scharfen Bild mit `eager` (Working Set, text-100 / vector-30): FemtoVG 121 / 145 MB, mit `require_opengl` 97 / 119 MB, Skia-OpenGL 108 / 128 MB.

### Großes Fenster (2550×1375 physisch, text-100)

| Renderer | sichtbar und scharf | Scrollen 150 % | Scrollen 293 % | Working Set / privat am Ende |
|---|---:|---|---|---:|
| FemtoVG | 443 (436–453) ms | 120,0 fps, 0 % verpasst | 119,6 fps, 1,0 % | 215 / 455 MB |
| Skia-OpenGL | 306 (298–310) ms | 119,8 fps, 0,2 % | 120,0 fps, 0,8 % | 210 / 472 MB |
| Slint-Software | 77 (74–105) ms | 120,1 fps, 0 % | **82,7 fps, 22,8 %** | 73 / 55 MB |
| Skia-Software | 84 (82–87) ms | 119,7 fps, 0,2 % | **76,3 fps, 69,5 %** | 75 / 59 MB |

Startzeiten hier alle über `--frame-hook`. Scrollzahlen für FemtoVG und Skia-OpenGL mit vector-30, für die Software-Renderer mit text-100 (vector-30 dort: 84 bzw. 77 fps bei 293 %).

- Im Standardfenster halten auch die Software-Renderer 120 Hz (121 fps, 0–0,6 % verpasst). Bei 150 % bedecken die Seiten nur die Hälfte des Fensters; bei 293 % muss jedes der 3,5 Millionen Pixel aus einer Kachel kopiert werden, und dafür reichen 8,3 ms nicht.
- Eine erste Messung von Slint-Software mit 55 fps im kleinen Fenster lief unter Last durch das Spiel und ist verworfen.
- Die Software-Renderer sind damit kein Hauptrenderer, aber ein brauchbarer Rückfall auf Rechnern ohne GPU. Ein Wechsel vom Software- zum GPU-Renderer nach dem ersten Bild ist in Slint nicht vorgesehen: Der Renderer gilt für das ganze Backend.

## Nachschärfen nach dem Zoom

### Varianten (vector-30, Standardfenster)

| Variante | Mitte scharf | scharf (Spanne aller Schritte) | Sprung 150→293 % | nach dem Scrollen | schnelle Folge | Render-Aufruf Ø |
|---|---:|---:|---:|---:|---:|---:|
| Standard (2 Worker × 2 Raster-Threads, Mitte zuerst) | 39 ms | 77 (54–109) ms | 92 ms | 104 ms | 73 ms | 19,4 ms |
| zeilenweise statt Mitte zuerst | 50 ms | 77 (52–107) ms | 102 ms | 109 ms | 71 ms | 19,3 ms |
| grobe Seitenstufe 0,5 | 42 ms | 72 (53–91) ms | 93 ms | 102 ms | 73 ms | 19,6 ms |
| 4 Raster-Threads für sichtbare Kacheln | 38 ms | 62 (44–79) ms | 53 ms | 96 ms | 52 ms | 18,4 ms |
| 3 Worker | 45 ms | 64 (50–91) ms | 59 ms | 91 ms | 61 ms | 20,2 ms |
| 4 Worker | 47 ms | 63 (52–81) ms | 57 ms | 86 ms | 55 ms | 21,0 ms |
| **3 Worker + 4 Raster-Threads sichtbar** | 39 ms | **56 (40–76) ms** | 69 ms | **84 ms** | **48 ms** | 19,3 ms |
| dasselbe mit Skia-OpenGL | 38 ms | 57 (40–79) ms | 51 ms | 89 ms | 52 ms | 19,2 ms |

Streuung zwischen den Läufen: bei „scharf“ höchstens ±3 ms, außer beim Sprung (bis ±18 ms). Erstes Bild nach dem Zoomschritt in allen Varianten nach 2–5 ms, nach dem Scrollen nach 9–14 ms.

text-100 zum Vergleich: Standard scharf nach 39 ms (30–50), Mitte nach 38 ms; mit 3 Workern und 4 Raster-Threads auf Skia-OpenGL 38 ms. Textseiten rendern in 6 ms; dort ist kaum etwas zu holen.

- **Mitte zuerst** ändert die Zeit bis zur ganz scharfen Ansicht nicht, aber die Bildmitte – wohin der Blick geht – ist 11 ms (Schritt) bis 34 ms (Sprung) früher scharf. Bleibt Standard.
- **Mehr Raster-Threads für sichtbare Kacheln** wirken am stärksten beim Sprung über mehrere Stufen (92 → 53 ms): Dort sind alle sichtbaren Kacheln neu und jeder Aufruf profitiert. Für Vorrat bleibt es bei zwei Raster-Threads, damit die Vorausladung die Kerne nicht verstopft.
- **Mehr Worker** helfen, solange Kerne frei sind; ab vier Workern wird jeder Aufruf langsamer (21 statt 19 ms), weil sich Worker und Raster-Threads die sechs Kerne teilen. Drei Worker mit vier Raster-Threads für sichtbare Kacheln ist die beste gemessene Kombination.
- **Grobe Zwischenstufe**: Bei 256 MB Budget bringt sie nichts, weil die alten Kacheln vergrößert stehen bleiben, bis die neuen da sind. Sie kostet 24 zusätzliche Render-Aufrufe je Lauf (296 statt 272). Bei knappem Budget sieht es anders aus:

| vector-30, Budget 48 MB | Bilder mit weißen Flächen nach dem Zoom | größter weißer Anteil |
|---|---:|---:|
| ohne grobe Stufe | 4 nach dem Scrollen, 0–2 bei schneller Folge | 10–12 % (nach dem Scrollen), bis 19 % (schnelle Folge) |
| mit grober Stufe 0,5 | 0 | 0 % |

- **Abbruch laufender Aufträge**: Beim Zoom liefen im Mittel 0 (reguläre Schritte, Sprung, nach dem Scrollen) bis 0,3 (schnelle Folge) veraltete Aufrufe, und der erste Aufruf der neuen Stufe startete in allen Läufen sofort (0 ms Wartezeit). Auch direkt nach 4 s Scrollen bei 293 % ist die Vorausladung fertig, bevor gezoomt wird. Ein Abbruch würde hier nichts beschleunigen. hayro 0.10 bietet ohnehin keine Unterbrechung mitten im Rendern: `render_into` hat keinen Abbruchpunkt, und die Gerätschnittstelle, über die man einen einbauen könnte, ist nicht öffentlich.

### Bildrate während des Nachschärfens

| vector-30 | Scrollen 150 % | Zoomphase | Scrollen 293 % | schnelle Zoomfolge |
|---|---|---|---|---|
| Standard (FemtoVG) | 120,2 fps, 0 % | 119,7 fps, 1,4 % | 120,2 fps, 0,6 % | 119,0 fps, 2,5 % |
| 3 Worker + 4 Raster sichtbar | 120,1 fps, 0 % | 118,5 fps, 1,6 % | 119,4 fps, 0,4 % | 117,0 fps, 3,1 % |
| dasselbe, Skia-OpenGL | 120,0 fps, 0 % | 119,2 fps, 1,6 % | 119,9 fps, 0,4 % | 118,5 fps, 2,3 % |
| Standard, Skia-wgpu¹ | 119,9 fps, 0,2 % | 119,9 fps, 0,5 % | 119,6 fps, 0,2 % | 120,0 fps, 0,6 % |
| Standard, FemtoVG¹ | 120,0 fps, 0 % | 119,4 fps, 1,3 % | 119,9 fps, 0,4 % | 119,0 fps, 2,3 % |

¹ gemessen über `--frame-hook`. Prozente: verpasste Bilder (Abstand über 12,5 ms).

- Die Maßnahmen ändern die Bildrate kaum; schneller nachschärfen heißt, dass mehr Kacheln pro Bild hochgeladen werden, daher bei schneller Zoomfolge 3,1 statt 2,5 %.
- Der Zoomschritt selbst kostet auf dem UI-Thread unter 0,5 ms (Layout, alle Kacheln umsetzen, Aufträge planen). Die einzelnen langen Bilder (vector-30 bis 30 ms, text-100 bis 40–60 ms, wenn viele Textkacheln gleichzeitig eintreffen) entstehen beim Zeichnen in Slint, vermutlich beim Hochladen vieler neuer Texturen in einem Bild.
- Skia mit wgpu verliert die wenigsten Bilder (0,5–0,6 %), startet aber langsamer und braucht mehr Speicher.

## Für blatt-view

Erkenntnisse, die der Planer in `crates/blatt-view` umsetzen sollte:

1. **Reihenfolge**: sichtbare Kacheln nach Abstand zur Bildmitte, dann Vorrat nach Abstand. Beim Zoom geht die Mitte 11–34 ms früher scharf.
2. **Ohne Viewport nicht planen**: Ein leerer sichtbarer Bereich (Fenster noch ohne Größe) darf die Warteschlange nicht ersetzen.
3. **Erste Seite vor dem Viewport**: Der Planer braucht einen Einstieg „plane mit angenommener Größe und Skalierung“ (gespeicherte Fenstergeometrie), damit Aufträge schon laufen, während die Oberfläche entsteht. Schlüssel der Kacheln enthalten die Skalierung, damit Kacheln einer falsch geratenen Skalierung nie als gültig gelten.
4. **Grobe Seitenstufe als Ersatzkachel**: ein Seitenbild bei 50 % Zoom × Skalierung (bei A4 und 125 %: 372×526 px, 0,8 MB), für sichtbare Seiten ohne jede Abdeckung vor allen anderen Aufträgen. Unabhängig vom Zoom, wird also beim Zoomen nicht neu gerendert. Nötig, sobald das Budget alte Zoomstufen verdrängt; bei großzügigem Budget wirkungslos, aber billig.
5. **Alte Stufe stehen lassen**, bis die sichtbaren Kacheln der neuen Stufe vollständig sind (wie im Spike) – das verhindert weiße Flächen ohne Zusatzaufwand.
6. **Zwei Prioritätsklassen beim Rendern**: Sichtbare Aufträge mit mehr Raster-Threads (4), Vorrat mit wenigen (1–2). Im Spike braucht das ein zweites Dokument je Render-Thread; sauberer ist, die Thread-Zahl in `blatt-render-hayro` pro Aufruf zu wählen – der `RenderContext` entsteht dort ohnehin für jeden Aufruf neu.
7. **Drei Render-Threads** auf sechs Kernen; allgemein etwa Kerne / 2, damit Raster-Threads Platz haben.
8. **Kein Abbruch laufender Aufträge nötig** für den Zoom; das Verwerfen wartender Aufträge reicht. Ein Abbruch würde erst bei langsameren Seiten oder Rechnern etwas bringen und braucht dann eine Abbruchmöglichkeit in hayro.

## Empfehlung für die echte Oberfläche

1. **Renderer: Skia, OpenGL zuerst.** Slint-Features `renderer-skia` und `renderer-skia-opengl`, keine Renderer-Vorgabe; Skia wählt dann OpenGL, sonst wgpu (D3D12), sonst Software. Sichtbar mit scharfer Seite nach 0,27 s statt 0,42 s, 120 Hz wie FemtoVG.
   - Kosten: +11 MB Binärdatei (30,3 statt 19,4 MB), beim ersten Build lädt `skia-bindings` vorkompilierte Bibliotheken von GitHub (Build-Zeit +2,5 min; offline braucht es einen Cache).
   - Frame-Zeiten misst der Rendering-Notifier nur mit OpenGL; für Messungen unter wgpu und Software den winit-Hook verwenden.
   - Wenn Skia zu schwer wiegt: FemtoVG mit `require_opengl()` (0,39 s sichtbar), dann aber ohne Rückfall bei fehlendem OpenGL 2.0.
2. **Start**: `MainWindow` sofort erzeugen, das Dokument auf den Render-Threads öffnen, die erste Seite sofort mit gespeicherter Fenstergröße und Skalierung anfordern, Ergebnisse vor `run()` und im `BeforeRendering` des ersten Bildes abholen. Ergebnisse über einen Kanal statt einzelner `invoke_from_event_loop`-Aufrufe sammeln.
3. **Nachschärfen**: drei Render-Threads, vier Raster-Threads für sichtbare Kacheln, Mitte zuerst, grobe Seitenstufe; alte Zoomstufe stehen lassen bis zur vollständigen neuen.
4. **Offen für die App**: Hochladen neuer Texturen auf eine feste Zahl je Bild begrenzen, um die einzelnen 30–60-ms-Bilder beim Nachschärfen zu glätten (nicht gemessen). Auf schwächeren Rechnern und mit großen Scans prüfen, ob dann doch laufende Aufträge abgebrochen werden müssen.

## Nachmessen

Der Prototyp ist seit dem 29. Dezember 2026 entfernt. Den Stand, mit dem gemessen wurde, holt dieser Befehl in einen eigenen Ordner; dort laufen auch die folgenden:

```powershell
git worktree add ../blatt-spikes b46893c
```

```powershell
cargo run --release -p render-spike -- gen target/spike/synthetic
```

Start mit Skia-OpenGL, ein Lauf:

```powershell
$env:SLINT_BACKEND = "winit-skia-opengl"; cargo run --release --features skia --manifest-path spikes/gui-slint/Cargo.toml --bin tiles -- --startup target/spike/synthetic/vector-30.pdf
```

Zoom mit der empfohlenen Aufteilung:

```powershell
cargo run --release --manifest-path spikes/gui-slint/Cargo.toml --bin tiles -- --bench --workers 3 --visible-raster 4 target/spike/synthetic/vector-30.pdf
```

Neue Optionen: `--startup`, `--start serial|async|eager`, `--require-gl`, `--frame-hook` (Pflicht für Skia-wgpu und die Software-Renderer), `--visible-raster N`, `--coarse ZOOM`, `--order center|scan`, `--window BxH`. Renderer über `SLINT_BACKEND` (`winit-femtovg`, `winit-skia-opengl`, `winit-skia-wgpu`, `winit-skia-software`, `winit-software`); Skia nur mit `--features skia`. Die Ausgabe enthält je Lauf eine `START`-Zeile, je Phase eine `PHASE`-Zeile und je Zoomschritt eine `ZOOM`-Zeile. Jeder Startwert stammt aus 7 Läufen, jeder Zoomwert aus 3 Läufen nach einem verworfenen; die Skalierung des letzten Laufs liegt in `%TEMP%\blatt-spike-dpr.txt`. `TILES_EVENTS=1` listet die winit-Ereignisse mit Zeitstempel.
