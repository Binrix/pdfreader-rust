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
| 9 | Viewer-Kern angepasst | Planen vor dem Fenster, grobe Seitenstufe, Raster-Threads pro Aufruf. [viewer-kern.md](viewer-kern.md) |
| 6 | Oberfläche | `blatt-app` öffnet, scrollt und zoomt PDFs in einem Slint-Fenster. Erste Seite scharf nach 0,42 s, Scrollen mit 120 Hz. [oberflaeche.md](oberflaeche.md) |

## Entschieden: FemtoVG als Slint-Renderer

`blatt-app` nutzt FemtoVG. Skia zeigt die erste Seite zwar gut 0,1 s früher, lädt beim Build aber vorkompilierte Bibliotheken von GitHub, und das ist nicht gewünscht. `require_opengl()` wird nicht gesetzt: Es spart nur rund 30 ms, und ohne OpenGL würde Slint dann nicht mehr auf den Software-Renderer ausweichen. Die erste Seite ist so nach etwa 0,43 s scharf.

## Viewer 0.1

Ziel ist, dass das Lesen vollständig funktioniert und die Zielwerte erreicht.

| # | Schritt | Ergebnis | wartet auf |
|---|---|---|---|
| 7 | **Suche, Miniaturen, Gliederungsleiste** | Viewer 0.1 | – |

## Bearbeiten 0.2

Dieser Abschnitt wird erst nach dem Viewer im Detail geplant.

- Objektmodell und Writer in `blatt-pdf`, zum Start mit lopdf. Gespeichert wird inkrementell.
- Die Seitenbefehle aus `blatt-doc` werden ans Speichern angebunden. Der Verlauf kommt auf Wunsch ins PDF, „Bereinigt speichern“ hinterlässt nur eine Markierung.
- Anmerkungen und Formulare.

## Später und nebenbei

- **Oberfläche:** Es fehlen Passwortabfrage, Programmsymbol und ein Hinweis bei nicht darstellbaren Seiten. Von Hand zu prüfen sind Drag & Drop aus dem Explorer, Touchpad, Screenreader und Bildschirme mit verschiedener Skalierung. Die Lizenzliste der Abhängigkeiten ist Pflicht vor einer Veröffentlichung. Siehe [oberflaeche.md](oberflaeche.md).
- **Systemschriften** (Schritt 8, zurückgestellt): Ein `font_resolver` für `blatt-render-hayro`. Nicht eingebettete CJK-Schriften werden bis dahin nicht gezeichnet, für Arial oder Times New Roman nimmt hayro eingebaute Ersatzschriften.
- **hayro:** Zwei Fehler sind upstream noch nicht gemeldet: Eine AES-256-Datei, bei der nur die Anhänge verschlüsselt sind, öffnet nicht. Eine abgeschnittene Datei bekommt nach der Reparatur 3.120 statt höchstens 142 Seiten. Der Vergleich ist zu wiederholen, sobald PR #1395 (Transparenzgruppen) und Issue #1585 (Kontur mit Alpha) erledigt sind.
- **Slint:** Drei Detailfragen zur Lizenz stehen in [lizenz-slint.md](lizenz-slint.md). Die Frage zu Plugin-Panels muss geklärt sein, bevor die Plugin-API festgeschrieben wird.
- **Text:** Suche in Arabisch und Hebräisch, Lesereihenfolge bei Tabellen, siehe [spike-text.md](spike-text.md).
