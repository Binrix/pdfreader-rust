# Fahrplan

Stand: 22. Dezember 2026. Renderer ist hayro, Oberfläche ist Slint. PDFium bleibt nur zum Vergleich im Workspace und wird nicht ausgeliefert.

Jeder Schritt bekommt eine eigene Sitzung auf einem eigenen Branch. Die Spalte „wartet auf“ zeigt, was vorher fertig sein muss.

## Erledigt

| # | Schritt | Ergebnis |
|---|---|---|
| 1 | Darstellungstreue | Bei hayro bleiben. Echte Dokumente unterscheiden sich nur in der Kantenglättung. 100 Test-PDFs über `tools/fetch-corpus.ps1`. [spike-treue.md](spike-treue.md) |
| 2 | Slint-Lizenz | Kein Hindernis. Slint unter der gebührenfreien Lizenz 2.0, der Kern bleibt MIT/Apache. Pflicht: `AboutSlint` in einem Über-Dialog. [lizenz-slint.md](lizenz-slint.md) |
| 3 | Start und Nachschärfen | Erste Seite scharf nach 0,27 s (Skia) oder 0,40 s (FemtoVG), nach dem Zoom scharf nach 56 statt 77 ms. [spike-gui-3.md](spike-gui-3.md) |
| 4 | Viewer-Kern | Crate `blatt-view`. [viewer-kern.md](viewer-kern.md) |
| 5 | Text und Gliederung | Crate `blatt-text`. [spike-text.md](spike-text.md) |

## Offene Entscheidung

**Slint-Renderer für `blatt-app`: Skia oder FemtoVG.** Skia zeigt die erste Seite 0,13 s früher. Dafür wird das Programm 11 MB größer, und der erste Build lädt vorkompilierte Bibliotheken von GitHub.

## Viewer 0.1

Ziel ist, dass das Lesen vollständig funktioniert und die Zielwerte erreicht.

| # | Schritt | Ergebnis | wartet auf |
|---|---|---|---|
| 8 | **Systemschriften**: Ein `font_resolver` für `blatt-render-hayro`. Nicht eingebettete CJK-Schriften werden heute gar nicht gezeichnet, für Arial oder Times New Roman nimmt hayro eingebaute Ersatzschriften. | CJK-Testseite sichtbar, Vergleich mit dem Corpus wiederholt | – |
| 9 | **Viewer-Kern anpassen**: Die Erkenntnisse aus Schritt 3 übernehmen: planen, bevor das Fenster seine Größe kennt, eine grobe Seitenstufe als Ersatz, Zahl der Raster-Threads pro Aufruf. | `blatt-view` und `blatt-render-hayro` erweitert | 8, weil beide `blatt-render-hayro` ändern |
| 6 | **Oberfläche**: Ein Slint-Fenster in `blatt-app` mit Öffnen, Scrollen, Zoom, Seitenanzeige und Über-Dialog mit `AboutSlint`. | Erste benutzbare Version, gegen die Werte der Spikes gemessen | 9 und der Entscheidung zum Slint-Renderer |
| 7 | **Suche, Miniaturen, Gliederungsleiste** | Viewer 0.1 | 6 |

## Bearbeiten 0.2

Dieser Abschnitt wird erst nach dem Viewer im Detail geplant.

- Objektmodell und Writer in `blatt-pdf`, zum Start mit lopdf. Gespeichert wird inkrementell.
- Die Seitenbefehle aus `blatt-doc` werden ans Speichern angebunden. Der Verlauf kommt auf Wunsch ins PDF, „Bereinigt speichern“ hinterlässt nur eine Markierung.
- Anmerkungen und Formulare.

## Nebenbei zu klären

- **hayro:** Zwei Fehler sind upstream noch nicht gemeldet: Eine AES-256-Datei, bei der nur die Anhänge verschlüsselt sind, öffnet nicht. Eine abgeschnittene Datei bekommt nach der Reparatur 3.120 statt höchstens 142 Seiten. Der Vergleich ist zu wiederholen, sobald PR #1395 (Transparenzgruppen) und Issue #1585 (Kontur mit Alpha) erledigt sind.
- **Slint:** Drei Detailfragen zur Lizenz stehen in [lizenz-slint.md](lizenz-slint.md). Die Frage zu Plugin-Panels muss geklärt sein, bevor die Plugin-API festgeschrieben wird.
- **Text:** Suche in Arabisch und Hebräisch, Lesereihenfolge bei Tabellen, siehe [spike-text.md](spike-text.md).
