# Fahrplan

Stand: 21. Dezember 2026. Vorläufig gewählt sind hayro als Renderer und Slint als Oberfläche. Begründung und Messwerte stehen in den Spike-Berichten unter `docs/`.

Jeder Schritt bekommt eine eigene Sitzung auf einem eigenen Branch. Die Spalte „wartet auf“ zeigt, welche Schritte vorher fertig sein müssen.

## Abschnitt 1: Spike abschließen

Ziel ist eine endgültige Technikentscheidung.

| # | Schritt | Ergebnis | wartet auf |
|---|---|---|---|
| 1 | **Darstellungstreue**: Den Corpus mit 50–100 frei lizenzierten PDFs füllen. Abgedeckt werden sollen Scans, Formulare, Transparenz, eingebettete und fehlende Schriften sowie absichtlich kaputte Dateien. Danach hayro per `render-spike diff` gegen PDFium vergleichen und die Abweichungen nach Ursache ordnen. | Bezugsskript mit Quelle, Lizenz und Prüfsumme je Datei, dazu `docs/spike-treue.md` und die Entscheidung für einen Renderer | – |
| 2 | **Slint-Lizenz**: Die aktuellen Lizenztexte prüfen: GPLv3, die gebührenfreie Lizenz und die kommerzielle Lizenz. Zu klären ist, was sie für einen Kern unter MIT/Apache, für Erweiterungen und für die Verteilung bedeuten. | `docs/lizenz-slint.md` mit einer Empfehlung | – |
| 3 | **Start und Nachschärfen**: Das Fenster sofort zeigen und die Slint-Renderer (FemtoVG, Skia, Software) beim Start messen. Außerdem das Nachschärfen nach dem Zoom beschleunigen. Die Arbeit läuft im Spike `tiles`. | `docs/spike-gui-3.md` | einem ruhigen Rechner, also nach 1, 4 und 5 |

## Abschnitt 2: Viewer 0.1

Ziel ist, dass das Lesen vollständig funktioniert und die Zielwerte erreicht.

| # | Schritt | Ergebnis | wartet auf |
|---|---|---|---|
| 4 | **Viewer-Kern**: Das, was sich im Spike bewährt hat, wird zur Bibliothek, unabhängig von der Oberfläche. Dazu gehören das Seitenlayout, ein Kachel-Cache mit Speicherbudget, ein Planer mit Prioritäten und festem Vorausladefenster sowie der Abbruch. | Crate `blatt-view` mit Tests | – |
| 5 | **Text und Gliederung**: Text samt Positionen lesen, als Grundlage für Suchen, Markieren und Kopieren. Dazu die Gliederung (Outlines) lesen. Zuerst prüfen, was hayro dafür liefert. | Funktionen im Kern, dazu `docs/spike-text.md` | – |
| 6 | **Oberfläche**: Ein Slint-Fenster in `blatt-app` mit Öffnen, Scrollen, Zoom und Seitenanzeige auf Basis von `blatt-view`. | Erste benutzbare Version | 2, 3, 4 |
| 7 | **Suche, Miniaturen, Gliederungsleiste** | Viewer 0.1 | 5, 6 |

## Abschnitt 3: Bearbeiten 0.2

Dieser Abschnitt wird erst nach dem Viewer im Detail geplant.

- Objektmodell und Writer in `blatt-pdf`, zum Start mit lopdf. Gespeichert wird inkrementell.
- Die Seitenbefehle aus `blatt-doc` werden ans Speichern angebunden. Der Verlauf kommt auf Wunsch ins PDF, „Bereinigt speichern“ hinterlässt nur eine Markierung.
- Anmerkungen und Formulare.
