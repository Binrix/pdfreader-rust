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
| 7 | Suche, Miniaturen, Gliederungsleiste | Suche mit erstem Treffer nach etwa 10 ms, Seitenleiste mit Gliederung und Miniaturen, Pixeltest für jedes gezeichnete Bild. Start und Bildrate unverändert. [suche-seitenleiste.md](suche-seitenleiste.md) |

## Entschieden: FemtoVG als Slint-Renderer

`blatt-app` nutzt FemtoVG. Skia zeigt die erste Seite zwar gut 0,1 s früher, lädt beim Build aber vorkompilierte Bibliotheken von GitHub, und das ist nicht gewünscht. `require_opengl()` wird nicht gesetzt: Es spart nur rund 30 ms, und ohne OpenGL würde Slint dann nicht mehr auf den Software-Renderer ausweichen. Die erste Seite ist so nach etwa 0,43 s scharf.

## Viewer 0.1

Ziel ist, dass das Lesen vollständig funktioniert und die Zielwerte erreicht.

Alle bisher geplanten Schritte sind erledigt. Vom Kernumfang „Lesen“ aus dem [Konzept](konzept.html) fehlen noch: Text markieren und kopieren, anklickbare Links, Trefferliste, Einzel- und Doppelseite, zuletzt geöffnete Dateien mit Leseposition und Drucken. Als Nächstes steht die Bewertung des tempokritischen Codes an, siehe „Später und nebenbei“.

## Bearbeiten 0.2

Dieser Abschnitt wird erst nach dem Viewer im Detail geplant.

- Objektmodell und Writer in `blatt-pdf`, zum Start mit lopdf. Gespeichert wird inkrementell.
- Die Seitenbefehle aus `blatt-doc` werden ans Speichern angebunden. Der Verlauf kommt auf Wunsch ins PDF, „Bereinigt speichern“ hinterlässt nur eine Markierung.
- Anmerkungen und Formulare.

## Später und nebenbei

- **Code-Bewertung mit höherem Denkaufwand** (als Nächstes): Den Code prüfen, der über das Tempo entscheidet: Planer und Kachel-Cache in `blatt-view`, `blatt-render-hayro`, das Zeichnen in `blatt-app` (`app`, `tiles`, `backlog`) sowie Miniaturen und Suche. Bekannt ist, dass tausende Treffer bei 33 % Zoom die Bildrate auf 112 drücken, mit einzelnen Bildern von 35 ms. Gefragt sind Vorschläge zu Optimierungen, Lesbarkeit und Best Practices. Tempo-Vorschläge werden mit Messungen belegt, umgesetzt wird erst nach Auswahl. Danach nach jedem Schritt wiederholen, der solchen Code ändert.
- **Oberfläche:** Es fehlen Passwortabfrage, Programmsymbol und ein Hinweis bei nicht darstellbaren Seiten. Von Hand zu prüfen sind Drag & Drop aus dem Explorer, Touchpad, Screenreader und Bildschirme mit verschiedener Skalierung. Die Lizenzliste der Abhängigkeiten ist Pflicht vor einer Veröffentlichung. Siehe [oberflaeche.md](oberflaeche.md).
- **Systemschriften** (Schritt 8, zurückgestellt): Ein `font_resolver` für `blatt-render-hayro`. Nicht eingebettete CJK-Schriften werden bis dahin nicht gezeichnet, für Arial oder Times New Roman nimmt hayro eingebaute Ersatzschriften. Im selben Schritt: Text durchsuchbar machen, dessen Schrift nur Glyphennummern nennt (`g138`), indem die installierte Originalschrift die Buchstaben liefert und die Zeichenbreiten die Zuordnung bestätigen. Mit Cambria und `pdfjs-TAMReview` passten im Versuch alle 80 Zeichen, siehe [suche-seitenleiste.md](suche-seitenleiste.md). Denkaufwand: high.
- **hayro:** Zwei Fehler sind upstream noch nicht gemeldet: Eine AES-256-Datei, bei der nur die Anhänge verschlüsselt sind, öffnet nicht. Eine abgeschnittene Datei bekommt nach der Reparatur 3.120 statt höchstens 142 Seiten. Der Vergleich ist zu wiederholen, sobald PR #1395 (Transparenzgruppen) und Issue #1585 (Kontur mit Alpha) erledigt sind.
- **Slint:** Drei Detailfragen zur Lizenz stehen in [lizenz-slint.md](lizenz-slint.md). Die Frage zu Plugin-Panels muss geklärt sein, bevor die Plugin-API festgeschrieben wird.
- **Text:** Suche in Arabisch und Hebräisch, Lesereihenfolge bei Tabellen, siehe [spike-text.md](spike-text.md).
