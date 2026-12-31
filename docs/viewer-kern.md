# Viewer-Kern (`blatt-view`)

Stand 22.12.2026 · Schritte 4 und 9 aus dem [Fahrplan](fahrplan.md), seither geändert in [zoomen-speicher.md](zoomen-speicher.md), [seitenrand.md](seitenrand.md) und [seitenanordnung.md](seitenanordnung.md)

Die Crate `crates/blatt-view` übernimmt, was sich in den Kachel-Spikes ([spike-gui-2.md](spike-gui-2.md), [spike-gui-3.md](spike-gui-3.md)) bewährt hat, als Bibliothek ohne Oberfläche. Sie hängt nur von `blatt-render` ab, besitzt keine Threads und blockiert nie. Die Oberfläche ruft sie auf dem UI-Thread auf und verteilt die Render-Aufträge selbst auf Worker-Threads. `Viewer` ist `Send` und kann deshalb auch auf einem anderen Thread entstehen und die erste Seite planen.

## Ablauf

```text
UI: Start/Scrollen/Zoom ──► Viewer::set_view / set_viewport / set_zoom ──► Plan { jobs }
                                                                            │
                                                     JobQueue::replace ◄────┘
Worker: JobQueue::pop ─► Renderer::render_tile ─► Job::cut ─► (Job, Outcome) an den UI-Thread
UI: Viewer::finish(job, outcome); JobQueue::complete(job)
UI: pro Bild Viewer::frame() ─► Seitenflächen + Kacheln mit src/dst
```

## API

| Aufruf | Zweck |
|---|---|
| `Viewer::new(seitengrößen, Config)` | Seitengrößen in Punkt; Start bei Zoom 1, Geräteskalierung 1, leerem Viewport |
| `set_view(zoom, geräteskalierung, Rect) -> Plan` | alles auf einmal setzen, ohne den Viewport zu verschieben; Einstieg vor dem Fenster mit der gespeicherten Geometrie |
| `arrange(anordnung, zoom, geräteskalierung, größe, stelle) -> Plan` | Anordnung und Zoom in einem Schritt setzen. `stelle` bekommt das neue Layout und nennt den Viewport darin; so entstehen nur ein Layout und ein Plan |
| `set_viewport(Rect) -> Plan` | Viewport in Geräte-Pixeln des Dokuments; der Kern übernimmt ihn unverändert, das Scrollen bleibt bei der Oberfläche. Ein leerer Viewport verwirft nichts. Beim Blättern verschiebt eine neue Höhe die Reihen; der Viewport geht mit seiner Reihe mit |
| `set_zoom(zoom, anker) -> Plan` | Der Dokumentpunkt unter dem Anker (relativ zum Viewport) bleibt stehen; den neuen Viewport liest die UI mit `viewport()` zurück |
| `set_device_scale(s) -> Plan` | Monitorwechsel: neues Layout, der Viewport wächst mit und behält seine Mitte |
| `revise(änderungen, zoom, stelle) -> Plan` | Einzelne Seiten sehen ab jetzt anders aus, oder es kommen, gehen und wandern welche. Alle anderen behalten ihre Kacheln und nehmen sie an ihren neuen Platz mit. Was von den geänderten im Blick ist, dreht der Kern mit und zeigt es, bis die neuen Kacheln da sind; späte Ergebnisse von vorher verfallen. Siehe [drehen-speichern.md](drehen-speichern.md) und [seiten-loeschen.md](seiten-loeschen.md) |
| `plan() -> Plan` | den aktuellen Plan noch einmal holen, etwa weil zurückgehaltene Aufträge jetzt laufen können |
| `set_budget(bytes) -> Plan` | Budget ändern und sofort verdrängen |
| `Job::cut(&Tile) -> Outcome` | schneidet die gerenderte Kachel in GPU-Kacheln; gehört auf den Render-Thread |
| `finish(&Job, Outcome) -> bool` | Ergebnis eines Auftrags zurückgeben; `true`, wenn sich das Bild ändern kann |
| `frame() -> Frame` | sichtbare Seiten, zeichenbare Kacheln in Zeichenreihenfolge, `complete` |
| `is_awaited(&RenderKey) -> bool` | ob die Ansicht jetzt auf diese Kachel wartet; die Priorität im Auftrag sagt nur, was beim Abholen galt |
| `coarse_key(seite)` | Schlüssel des groben Seitenbilds, etwa zur Anzeige oder für Tests |
| `layout()`, `viewport()`, `scale()`, `cache_bytes()`, `outstanding()` | Zustand für Anzeige und Statistik |

`Plan.jobs` ist die **vollständige** Liste der noch gebrauchten Aufträge, dringendste zuerst. Die UI ersetzt damit ihre Warteschlange (`JobQueue::replace`). Ein Auftrag behält seine ID, solange er gebraucht wird; die Warteschlange erkennt daran, dass er schon läuft. Nicht mehr gebrauchte Aufträge bekommen ihr `CancelToken` gesetzt und werden übersprungen, solange sie noch warten. Laufende hayro-Aufrufe laufen zu Ende; laut Spike lohnt ein Abbruch mitten im Rendern nicht.

`JobQueue` ist ein kleiner Baustein für die Worker-Threads (Mutex und Condvar, wie im Spike). Die Arbeitsschleife steht in `render` (`blatt-app/src/document.rs`), weil sie nach einem Absturz des Renderers das Dokument neu öffnet. `JobQueue::complete` ruft die UI erst **nach** `Viewer::finish` auf: Bis dahin führt der Kern den Auftrag noch als offen, und die Warteschlange muss ihn als laufend kennen, sonst würde er doppelt gerendert. Sind mehrere Seiten sichtbar, bekommt ein freier Thread zuerst eine Kachel von einer Seite, an der noch niemand arbeitet: Threads auf derselben Bildseite müssten aufeinander warten (siehe [bildseiten.md](bildseiten.md)).

`Viewer<P>`, `Outcome<P>` und die übrigen Typen haben den Pixelpuffer `P` als Parameter. Der Trait `PixelBuffer` verlangt davon nur wenig: anlegen in einer Größe und die Bytes zum Lesen und Schreiben. So schreibt der Render-Thread gleich in den Puffer, aus dem die Oberfläche zeichnet, und der Kern weiß trotzdem nichts von ihr. In `blatt-app` ist das `Pixels`, eine Hülle um Slints `SharedPixelBuffer`; die Tests nehmen `Vec<u8>`.

Jede `Drawable` trägt ein `Arc<GpuTile<P>>` (RGBA, vormultipliziert, eindeutige ID), einen Quellbereich `src` in Kachelpixeln und ein Ziel `dst` in Dokumentpixeln. `sharp == false` kennzeichnet Ersatzkacheln, die die UI weich filtern kann. Die Grenzen zwischen ihnen liegen selten auf ganzen Pixeln, die UI rundet sie deshalb nach außen.

## So ruft die Oberfläche den Kern auf

**Start** (Ziel: erste Seite scharf im ersten Bild):

1. Dokument öffnen, Seitengrößen lesen, `Viewer::new`.
2. Mit der gespeicherten Fenstergeometrie planen: `set_view(zoom, skalierung, Rect::new(x, y, breite × skalierung, höhe × skalierung))`, die Aufträge in die `JobQueue`, Render-Threads starten. Erst danach `MainWindow` erzeugen.
3. Ergebnisse über einen Kanal sammeln und vor `run()` sowie im `BeforeRendering` des ersten Bildes abholen (`finish`, dann `complete`).
4. Sobald echte Größe und Skalierung bekannt sind, `set_view` erneut aufrufen (oder `set_device_scale` und `set_viewport`) und die Warteschlange ersetzen. Meldet das Fenster vorher einen leeren Bereich, liefert `set_viewport` die bisherigen Aufträge unverändert zurück; die Warteschlange zu ersetzen, schadet dann nicht.

**Zoom:** `set_zoom(zoom, anker)` mit dem Mauszeiger oder der Bildmitte als Anker, `JobQueue::replace(plan.jobs)`, die Scrollposition aus `viewport()` übernehmen, neu zeichnen. Das erste Bild nach dem Zoom besteht aus den alten, skalierten Kacheln.

**Render-Threads:** drei auf sechs Kernen (allgemein etwa Kerne / 2), mit `HayroRenderer::with_raster_threads_by_priority(4, 2)`. Der erste öffnet das Dokument, die anderen bekommen es mit `HayroDoc::share`.

## Bausteine

1. **Layout** (`Layout`): Reihen aus einer oder zwei Seiten (`Arrangement`) untereinander, jede für sich waagerecht zentriert, mit Abstand (`page_gap` in logischen Pixeln × Geräteskalierung, also unabhängig vom Zoom). Alle Positionen sind ganze Geräte-Pixel, die Seitengröße kommt aus `TileGrid` und passt damit genau zu den gerenderten Pixeln. Die Seite wird je Achse auf diese ganzen Pixel gestreckt. Wer zwischen Punkt und Pixel umrechnet, nimmt deshalb `PageSlot::scale_x` und `scale_y`, nicht `Layout::scale` (siehe [seitenrand.md](seitenrand.md)). Gerendert wird in Skalierung = Zoom × Geräteskalierung, also bei 125 % Windows-Skalierung in echter Bildschirmauflösung. `pages_in` und `to_page` finden die Reihe per Binärsuche. Beim Blättern hat jede Reihe mindestens die Höhe des Fensters für sich, siehe [seitenanordnung.md](seitenanordnung.md).
2. **Planer**: Reihenfolge eines Plans:
   1. grobe Seitenbilder für sichtbare Seiten ohne Abdeckung (siehe 5), nächste Seite zuerst;
   2. sichtbare Render-Kacheln (`Priority::Visible`), von der Bildmitte aus – laut Spike wird die Mitte so 11–34 ms früher scharf;
   3. das feste Vorausladefenster (`Priority::Neighbor`), das den Viewport um `prefetch` Viewport-Größen je Seite erweitert (Standard 1,0), nächste zuerst. Beim Blättern gehört auch der Anfang der nächsten und der vorigen Reihe dazu, wenn er weiter weg liegt.

   Render-Aufrufe sind 1024 px groß. Ein leerer Viewport ändert nichts: Der Plan enthält dann die bisherigen offenen Aufträge in ihrer Reihenfolge.
3. **Kachel-Cache**: Einheit ist die Render-Kachel; der Render-Thread hat sie schon in GPU-Kacheln zu 256 px zerlegt. Das Budget zählt die RGBA-Bytes. Verdrängt wird in dieser Reihenfolge:
   1. was nicht gebraucht wird, nach LRU;
   2. grobe Seitenbilder, die gerade nichts abdecken, nach LRU;
   3. Vorausladekacheln, die hinterste zuerst.

   Sichtbare Kacheln und Kacheln, die gerade eine sichtbare Lücke füllen, werden nie verdrängt und dürfen das Budget überschreiten.
4. **Ersatzsuche**: Fehlt eine sichtbare Kachel, sucht der Kern im Cache Kacheln derselben Seite in anderen Stufen (alte Zoomstufen, grobe Seitenbilder, andere Geräteskalierung), beschneidet sie auf die Lücke und skaliert sie auf den aktuellen Zoom. Feinere Stufen schlagen gröbere (verkleinert bleibt scharf, vergrößert wird weich). Für jede Lücke geht der Kern die Stufen von der besten zur schlechtesten durch und hört nach der ersten auf, die sie allein füllt. Alles darunter wäre unsichtbar, würde aber hochgeladen und vor dem Verdrängen geschützt. Gezeichnet wird die schlechteste zuerst, scharfe Kacheln zuletzt. Welche Kacheln eine Lücke füllen, bestimmt der Kern schon beim Planen, nicht erst beim nächsten Bild: Sonst könnte eine eintreffende neue Kachel die alte Stufe verdrängen, bevor das erste Bild nach dem Zoom gezeichnet ist.
5. **Grobe Seitenstufe**: ein Seitenbild in einem Aufruf bei `coarse_zoom` × Geräteskalierung (Standard 0,5, bei A4 und 125 % also 372×527 px, 0,8 MB). Es hängt nicht vom Zoom ab und wird deshalb beim Zoomen nicht neu gerendert. Angefordert wird es vor allen anderen Aufträgen, aber nur für sichtbare Seiten, auf denen eine Lücke bleibt, die keine vorhandene Stufe vollständig füllt. Bei großzügigem Budget decken die alten Zoomstufen alles, und es entstehen keine zusätzlichen Aufrufe. Die längere Seite ist auf `COARSE_MAX_EDGE` = 2048 px begrenzt, damit Plakatseiten keinen riesigen Aufruf erzeugen.
6. **Raster-Threads pro Aufruf** (`blatt-render-hayro`): `HayroRenderer::with_raster_threads_by_priority(sichtbar, übrige)` wählt die Zahl der Raster-Threads nach der `Priority` des Auftrags. vello_cpu baut für jeden Aufruf einen eigenen Thread-Pool. Das kostet rund 0,5 ms je Kachel, dafür ist die Zahl jedes Mal frei wählbar. Im Spike brauchte das ein zweites Dokument pro Render-Thread. Der `Renderer`-Trait bleibt unverändert, die Priorität steckt schon in `TileRequest`.

## Annahmen und Abweichungen von den Spikes

- **Koordinaten** sind `f64` in Geräte-Pixeln. Mit `f32` wäre ein langes Dokument bei hohem Zoom (Millionen Pixel hoch) nicht mehr pixelgenau.
- **Cache-Schlüssel** enthalten, wie oft sich die Seite geändert hat, die Skalierung als exakte `f32`-Bits und die Kantenlänge des Rasters. Gleiche Zoomstufen treffen den Cache also nur, wenn der Zoom exakt reproduzierbar ist (feste Stufen). Kacheln einer falsch geratenen Skalierung gelten nie als scharf; sie dienen nur als Ersatz, und späte Ergebnisse dafür werden verworfen.
- **Abdeckung statt „keinerlei Abdeckung“**: Die grobe Stufe wird schon angefordert, wenn eine sichtbare Lücke von keiner einzelnen vorhandenen Stufe ganz gefüllt wird, nicht erst, wenn die Seite gar keine Kachel hat. Sonst bliebe nach einem Zoom hinaus bei knappem Budget ein weißer Rand neben den alten Kacheln. Jedes Loch zählt, auch ein kleines. Eine Ausnahme für den Seitenrand ist nicht mehr nötig, weil jede Stufe die Seite genau füllt. Bei vorhandener scharfer Vorausladung entsteht kein zusätzlicher Aufruf.
- **Grobe Stufe nur für sichtbare Seiten**: Der Spike forderte sie für alle Seiten im Vorausladefenster an und hielt sie außerhalb des Budgets. Hier zählt sie zum Budget, wird aber erst nach den nicht gebrauchten Kacheln verdrängt.
- **Budgetgekürztes Vorausladen**: Der Planer fordert Vorausladekacheln nur an, solange sie zusammen mit den sichtbaren Kacheln, den Ersatzkacheln in Gebrauch und den groben Seitenbildern ins Budget passen. Sonst würde jede neue Kachel eine ältere verdrängen, die sofort wieder angefordert wird.
- **Vorausladefenster auch waagerecht**: Der Spike lud im Band über und unter dem Viewport alle Spalten; der Kern erweitert den Viewport in beide Richtungen um eine Viewport-Größe. Bei Seiten, die ins Fenster passen, ist das gleich; bei 293 % Zoom fallen ferne Spalten weg.
- **Alte Zoomstufen** verwirft der Spike, sobald die neue Stufe vollständig ist. Der Kern behält sie als gewöhnliche, nicht gebrauchte Kacheln, solange das Budget reicht; das macht Zurückzoomen sofort scharf. Unter knappem Budget bleiben genau die alten Kacheln geschützt, die noch eine sichtbare Lücke füllen, auch zwischen zwei Bildern.
- **Fehler**: Eine Kachel, die nicht gerendert werden kann, fordert der Kern bei derselben Skalierung nicht erneut an. `complete` zählt sie nicht als fehlend; nach einem Zoomwechsel wird sie erneut versucht. Die grobe Stufe dient auch hier als Ersatz.
- **Späte Ergebnisse** einer verlassenen Zoomstufe werden verworfen. Bei derselben Stufe landen sie im Cache, auch wenn sie inzwischen außerhalb des Fensters liegen.
- **Deckende Seiten**: Ersatzkacheln werden auf die Lücke beschnitten, scharfe und Ersatzkacheln überlappen also nicht. Nur mehrere Ersatzstufen liegen übereinander; bei transparent gerenderten Seiten würde dort die gröbere durchscheinen.
- **Zoom** ist auf 0,05–32 begrenzt, die Geräteskalierung auf 0,25–8.

## Tests

`cargo test -p blatt-view`: Einheitstests je Modul und Verhaltenstests (`tests/viewer.rs`) mit einem Fake-Renderer, dessen Pixel ihre eigene Seitenposition kodieren. Bis auf einen laufen alle Tests deterministisch auf einem Thread. Abgedeckt sind:

- Reihenfolge und Prioritäten, Abbruch beim Scrollen, gleichbleibende IDs bei kleinen Bewegungen;
- Ersatzkacheln nach dem Zoom und ihre Abdeckung, feinere Ersatzstufen oben;
- Budget beim Scrollen durch 30 Seiten, gekürztes Vorausladen, sichtbare Kacheln über dem Budget;
- Pixel der GPU-Kacheln, Fehlerfall, späte Ergebnisse, Wechsel der Geräteskalierung;
- Planen vor dem Fenster: leerer Viewport behält die Aufträge, passende Aufträge überleben die echte Größe, eine falsch geratene Skalierung gilt nie als scharf;
- grobe Seitenstufe: zuerst und nur für sichtbare Seiten ohne Abdeckung, keine Anforderung, wo alte Kacheln decken, unabhängig vom Zoom, Größengrenze;
- Ersatzstufen: Eine Stufe genügt, wenn sie die Lücke füllt; sonst kommen schlechtere dazu, auch bei kleinen Löchern. Ein Zufallstest vergleicht 400 Ansichten Pixel für Pixel mit der Fassung, die alle Stufen zeichnet;
- alte Stufe unter knappem Budget: Nach jeder einzelnen neuen Kachel bleibt die Ansicht ohne weiße Fläche, danach wird die alte Stufe frei. Ohne den Schutz beim Planen schlägt dieser Test fehl.

Ein Test läuft mit zwei echten Worker-Threads über `JobQueue` und scrollt dabei. In `blatt-render-hayro` prüfen zwei Tests die Zuordnung der Raster-Threads und dass beide Prioritäten dieselben Pixel liefern, ein dritter den Wechsel des Arbeiter-Threads.

## Offene Punkte

- **Pixel nach dem Hochladen**: Kern und Oberfläche teilen sich die RGBA-Daten, aber die GPU hat sie noch einmal als Textur. Später könnte die UI die Daten nach dem Hochladen freigeben und das Budget die Texturen zählen.
- **Gesten-Zoom** mit beliebigen Zwischenwerten: Während der Geste nur skalieren (die Ersatzsuche liefert das Bild) und am Ende auf eine Stufe einrasten, sonst entsteht pro Zwischenwert ein eigener Cache-Satz.
- **Seitengrößen** müssen beim Öffnen alle bekannt sein. Bei sehr langen Dokumenten ist zu prüfen, wie schnell hayro sie liefert; sonst Platzhaltergrößen und Nachlayout.
- **Miniaturen** (`Priority::Thumbnail`) nutzt der Kern noch nicht; hayro rastert sie wie den Vorrat.
- **Abbruch laufender Aufrufe**: hayro 0.10 kann nicht mitten im Rendern abbrechen. Auf schwachen Rechnern und bei großen Scans ist zu prüfen, ob das nötig wird.
- **Messen**: Mit der Oberfläche ist der Kern vermessen, siehe [zoomen-speicher.md](zoomen-speicher.md); nur die weiße Fläche bei 48 MB Budget nicht. Die Ersatzsuche läuft bei Lücken in jedem Bild und bei jedem Plan über die Cache-Einträge der betroffenen Seiten; bei einigen hundert Einträgen sollte das unkritisch sein.
