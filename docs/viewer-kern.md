# Viewer-Kern (`blatt-view`)

Stand 21.12.2026 · Schritt 4 aus dem [Fahrplan](fahrplan.md)

Die Crate `crates/blatt-view` übernimmt, was sich im Kachel-Spike ([spike-gui-2.md](spike-gui-2.md)) bewährt hat, als Bibliothek ohne Oberfläche. Sie hängt nur von `blatt-render` ab, besitzt keine Threads und blockiert nie. Die Oberfläche (Schritt 6) ruft sie auf dem UI-Thread auf und verteilt die Render-Aufträge selbst auf Worker-Threads.

## Ablauf

```text
UI: Scrollen/Zoom ──► Viewer::set_viewport / set_zoom ──► Plan { jobs }
                                                            │
                                     JobQueue::replace ◄────┘
Worker: JobQueue::pop ─► Renderer::render_tile ─► (Job, Outcome) an den UI-Thread
UI: Viewer::finish(job, outcome); JobQueue::complete(job)
UI: pro Bild Viewer::frame() ─► Seitenflächen + Kacheln mit src/dst
```

## API

| Aufruf | Zweck |
|---|---|
| `Viewer::new(seitengrößen, Config)` | Seitengrößen in Punkt; Start bei Zoom 1, Geräteskalierung 1, leerem Viewport |
| `set_viewport(Rect) -> Plan` | Viewport in Geräte-Pixeln des Dokuments; der Kern übernimmt ihn unverändert, das Scrollen bleibt bei der Oberfläche |
| `set_zoom(zoom, anker) -> Plan` | Der Dokumentpunkt unter dem Anker (relativ zum Viewport) bleibt stehen; den neuen Viewport liest die UI mit `viewport()` zurück |
| `set_device_scale(s) -> Plan` | Monitorwechsel: neues Layout, der Viewport wächst mit und behält seine Mitte |
| `set_budget(bytes) -> Plan` | Budget ändern und sofort verdrängen |
| `finish(&Job, Outcome) -> bool` | Ergebnis eines Auftrags zurückgeben; `true`, wenn sich das Bild ändern kann |
| `frame() -> Frame` | sichtbare Seiten, zeichenbare Kacheln in Zeichenreihenfolge, `complete` |
| `drain_evicted() -> Vec<u64>` | IDs verdrängter GPU-Kacheln, damit die UI deren Texturen freigibt |
| `layout()`, `viewport()`, `scale()`, `cache_bytes()`, `outstanding()` | Zustand für Anzeige und Statistik |

`Plan.jobs` ist die **vollständige** Liste der noch gebrauchten Aufträge, dringendste zuerst. Die UI ersetzt damit ihre Warteschlange (`JobQueue::replace`). Ein Auftrag behält seine ID, solange er gebraucht wird; die Warteschlange erkennt daran, dass er schon läuft. Nicht mehr gebrauchte Aufträge bekommen ihr `CancelToken` gesetzt, wartende werden übersprungen, laufende brechen ab, sobald der Renderer das Token prüft.

`JobQueue` und `run_worker` sind ein kleiner Baustein für die Worker-Threads (Mutex und Condvar, wie im Spike). `JobQueue::complete` ruft die UI erst **nach** `Viewer::finish` auf: Bis dahin führt der Kern den Auftrag noch als offen, und die Warteschlange muss ihn als laufend kennen, sonst würde er doppelt gerendert.

Jede `Drawable` trägt ein `Arc<GpuTile>` (RGBA, vormultipliziert, eindeutige ID), einen Quellbereich `src` in Kachelpixeln und ein Ziel `dst` in Dokumentpixeln. `sharp == false` kennzeichnet Ersatzkacheln, die die UI weich filtern kann.

## Bausteine

1. **Layout** (`Layout`): Seiten untereinander, waagerecht zentriert, mit Abstand (`page_gap` in logischen Pixeln × Geräteskalierung, also unabhängig vom Zoom). Alle Positionen sind ganze Geräte-Pixel, die Seitengröße kommt aus `TileGrid` und passt damit genau zu den gerenderten Pixeln. Gerendert wird in Skalierung = Zoom × Geräteskalierung, also bei 125 % Windows-Skalierung in echter Bildschirmauflösung. `pages_in` findet die Seiten eines Bereichs per Binärsuche.
2. **Planer**: Sichtbare Render-Kacheln zuerst (`Priority::Visible`), dann das feste Vorausladefenster (`Priority::Neighbor`), das den Viewport um `prefetch` Viewport-Größen je Seite erweitert (Standard 1,0). Innerhalb jeder Gruppe gilt: nächste zur Viewport-Mitte zuerst. Render-Aufrufe sind 1024 px groß.
3. **Kachel-Cache**: Einheit ist die Render-Kachel; beim Eintreffen wird sie in GPU-Kacheln zu 256 px zerlegt. Das Budget zählt die RGBA-Bytes. Verdrängt wird zuerst, was weder sichtbar noch im Vorausladefenster liegt, nach LRU; danach Vorausladekacheln, die hinterste zuerst. Sichtbare und gerade als Ersatz gezeigte Kacheln werden nie verdrängt und dürfen das Budget überschreiten.
4. **Ersatzsuche**: Fehlt eine sichtbare Kachel, sucht `frame()` im Cache Kacheln derselben Seite in anderen Skalierungen, beschneidet sie auf die Lücke und skaliert sie auf den aktuellen Zoom. Feinere Stufen schlagen gröbere (verkleinert bleibt scharf, vergrößert wird weich). Gezeichnet wird die schlechteste zuerst, scharfe Kacheln zuletzt.

## Annahmen und Abweichungen vom Spike

- **Koordinaten** sind `f64` in Geräte-Pixeln. Mit `f32` wäre ein langes Dokument bei hohem Zoom (Millionen Pixel hoch) nicht mehr pixelgenau.
- **Cache-Schlüssel** enthalten die Skalierung als exakte `f32`-Bits. Gleiche Zoomstufen treffen den Cache also nur, wenn der Zoom exakt reproduzierbar ist (feste Stufen).
- **Budgetgekürztes Vorausladen**: Der Planer fordert Vorausladekacheln nur an, solange sie zusammen mit den sichtbaren ins Budget passen. Sonst würde jede neue Kachel eine ältere verdrängen, die sofort wieder angefordert wird. Im Spike fehlte diese Grenze; dort verdrängte der Cache einfach die entfernteste Kachel.
- **Vorausladefenster auch waagerecht**: Der Spike lud im Band über und unter dem Viewport alle Spalten; der Kern erweitert den Viewport in beide Richtungen um eine Viewport-Größe. Bei Seiten, die ins Fenster passen, ist das gleich; bei 293 % Zoom fallen ferne Spalten weg.
- **Alte Zoomstufen** verwirft der Spike, sobald die neue Stufe vollständig ist. Der Kern behält sie als gewöhnliche, nicht gebrauchte Kacheln. Das Budget räumt sie zuerst ab, bis dahin macht es das Zurückzoomen sofort scharf.
- **Abbruch**: Der Spike ließ laufende Aufträge zu Ende rendern. Der Kern setzt das `CancelToken`; wie früh das wirkt, hängt vom Backend ab.
- **Fehler**: Eine Kachel, die nicht gerendert werden kann, fordert der Kern bei derselben Skalierung nicht erneut an. `complete` zählt sie nicht als fehlend; nach einem Zoomwechsel wird sie erneut versucht.
- **Späte Ergebnisse** einer verlassenen Zoomstufe werden verworfen. Bei derselben Stufe landen sie im Cache, auch wenn sie inzwischen außerhalb des Fensters liegen.
- **Deckende Seiten**: Ersatzkacheln werden auf die Lücke beschnitten, scharfe und Ersatzkacheln überlappen also nicht. Nur mehrere Ersatzstufen liegen übereinander; bei transparent gerenderten Seiten würde dort die gröbere durchscheinen.
- **Zoom** ist auf 0,05–32 begrenzt, die Geräteskalierung auf 0,25–8.

## Tests

`cargo test -p blatt-view`: Einheitstests je Modul und Verhaltenstests (`tests/viewer.rs`) mit einem Fake-Renderer, dessen Pixel ihre eigene Seitenposition kodieren. Bis auf einen laufen alle Tests deterministisch auf einem Thread: Reihenfolge und Prioritäten, Abbruch beim Scrollen, gleichbleibende IDs bei kleinen Bewegungen, Ersatzkacheln nach dem Zoom und ihre Abdeckung, feinere Ersatzstufen oben, Budget beim Scrollen durch 30 Seiten, gekürztes Vorausladen, sichtbare Kacheln über dem Budget, Pixel der GPU-Kacheln, Fehlerfall, späte Ergebnisse, Wechsel der Geräteskalierung. Ein Test läuft mit zwei echten Worker-Threads über `JobQueue` und scrollt dabei.

## Offene Punkte

- **Pixel nach dem Hochladen**: Der Kern hält die RGBA-Daten auch dann, wenn die UI sie schon als Textur hat. Damit liegen die Pixel doppelt vor (CPU und GPU). Später könnte die UI die CPU-Kopie freigeben und das Budget die Texturen zählen.
- **Nachschärfen nach dem Zoom** (Folgerung 2 des Spikes): Eine grobe Zwischenstufe zuerst zu rendern, ist noch nicht eingebaut. Die Ersatzsuche zeigt sie aber schon an, sobald es sie gibt; der Planer müsste sie nur zuerst anfordern.
- **Gesten-Zoom** mit beliebigen Zwischenwerten: Während der Geste nur skalieren (die Ersatzsuche liefert das Bild) und am Ende auf eine Stufe einrasten, sonst entsteht pro Zwischenwert ein eigener Cache-Satz.
- **Zoom-Modi** wie Seitenbreite und ganze Seite sowie Seitendrehung (`/Rotate`) fehlen. Seiten unterschiedlicher Breite werden zentriert.
- **Seitengrößen** müssen beim Öffnen alle bekannt sein. Bei sehr langen Dokumenten ist zu prüfen, wie schnell hayro sie liefert; sonst Platzhaltergrößen und Nachlayout.
- **Miniaturen** (`Priority::Thumbnail`) nutzt der Kern noch nicht.
- **Zahl der Worker** und Raster-Threads wählt die App nach den verfügbaren Kernen.
- **Messen**: Der Kern selbst ist nicht vermessen. Die Spike-Messungen (120 Hz, Zeit bis scharf) sind mit `blatt-view` in Schritt 6 oder im Spike `tiles` zu wiederholen; `frame()` durchsucht bei Lücken den ganzen Cache, was bei einigen hundert Einträgen unkritisch sein sollte.
