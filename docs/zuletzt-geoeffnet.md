# Zuletzt geöffnete Dateien und Leseposition

Stand: 24. Dezember 2026 · nach Schritt 7 aus dem [Fahrplan](fahrplan.md)

Blatt bietet die zuletzt geöffneten Dateien an und öffnet jedes Dokument dort, wo zuletzt gelesen wurde.

Kurzfassung: Schon das erste Bild zeigt die gemerkte Stelle, auch auf Seite 650 von 1.298. Der Start mit einer Datei ist so schnell wie vorher; ohne Datei kosten zehn Einträge in der Startansicht rund 4 ms. Gespeichert werden nur Pfad, Seite, Seitenzahl und die Stelle auf der Seite, auf diesem Rechner und abschaltbar.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Datei öffnen | Klick in der Startansicht, oder Pfeil hoch/runter, Pos1/Ende und Enter oder Leertaste; Menü „Open recent“ |
| Eintrag entfernen | Kreuz am Eintrag oder Entf; nach einer Fehlermeldung auch „Remove from list“ in der Meldung |
| Alles löschen | „Clear list“ über der Liste oder im Menü |
| Ganz abschalten | `remember-files = false` in `settings.txt`, gilt ab dem nächsten Start |

- **Liste:** Startansicht und Menü zeigen die letzten 10 Dateien mit Name, Ordner und Seite. Die Pfeiltasten wirken sofort, ohne dass die Liste erst angewählt werden muss. Im Menü steht der Ordner nur dabei, wenn zwei Dateien gleich heißen.
- **Leseposition:** Sie gilt auf jedem Weg: Liste, Menü, Dialog, Ablegen, Kommandozeile. Auch wer dieselbe Datei noch einmal öffnet, bleibt an seiner Stelle.
- **Entfernen und Löschen** nehmen die Leseposition mit. Das gilt auch für das gerade offene Dokument: Es kommt erst wieder in die Liste, wenn es neu geöffnet wird.
- **Fehlende Datei:** Es kommt die gewohnte Meldung, der Eintrag bleibt stehen. Ob die Dateien der Liste noch da sind, prüft Blatt nicht vorher. Bei einem Netzlaufwerk könnte das viele Sekunden dauern.
- **Nicht in die Liste** kommt, was sich nicht öffnen lässt.

## Was gespeichert wird

`recent.txt` neben `settings.txt`, unter Windows also `%APPDATA%\Blatt\recent.txt`:

```text
file = C:\Users\ich\Dokumente\Bericht.pdf
page = 13
pages = 142
corner = 13, 0, 311.5
```

| Zeile | Bedeutung |
| --- | --- |
| `file` | vollständiger Pfad, wie zuletzt angegeben |
| `page` | Seite, auf der gelesen wurde; sie steht in der Liste |
| `pages` | Seitenzahl des Dokuments, nur für die Anzeige |
| `corner` | was links oben in der Ansicht stand: Seite und Punkt darauf, in PDF-Punkten. Fehlt die Zeile, beginnt die Ansicht am Anfang von `page` |

Mehr nicht: kein Datum, keine Uhrzeit, keine Dateigröße, keine Suchbegriffe, kein Inhalt. Die Reihenfolge der Einträge sagt, welche Datei zuletzt geöffnet wurde.

- **Grenzen:** 200 Dokumente, davon 10 in der Liste. Wird ein Eintrag entfernt, rückt ein älterer nach. Gelesen wird höchstens 1 MB.
- **Lesbar und änderbar:** eine Zeile je Wert, UTF-8. Unlesbares wird einzeln ausgelassen. Zeilen, die diese Version nicht kennt, bleiben beim Schreiben stehen.
- **Pfade, die kein gültiger Text sind:** Die Zeichen, die sich nicht schreiben lassen, stehen als Zahl da, etwa `%{D800}`. So lassen sich auch diese Dateien wieder öffnen.
- **Leere Liste:** Dann gibt es keine `recent.txt`. Daneben kann eine leere `recent.lock` liegen, siehe [Zwei Fenster](#zwei-fenster).
- **Abgeschaltet:** Mit `remember-files = false` liest und schreibt Blatt nichts und löscht beim nächsten Start auch, was schon gespeichert war. Wer die Zeile ändert, während Blatt läuft, verliert die Änderung beim Beenden nicht.

## Entscheidungen beim Bau

**Von Anfang an eingeschaltet.** Der Nutzer hat so entschieden (24. Dezember 2026). Weiterlesen funktioniert damit ohne Zutun, und alles bleibt auf dem Rechner. Dafür sieht jeder an demselben Benutzerkonto, welche Dateien zuletzt offen waren.

**Ein Zoom für alle Dateien, wie bisher.** Auch das hat der Nutzer so entschieden. Die Stelle hängt nicht vom Zoom ab, er muss also nicht dazugehören. Die Prozentzahl meint die wirkliche Größe auf dem Papier: Wie groß jemand Schrift braucht, hängt an den Augen und am Bildschirm, nicht an der Datei. „Seitenbreite“ passt sich ohnehin jeder Datei an. Ein Zoom je Datei würde außerdem offenlassen, was für eine neue Datei gilt. Einen Vorteil hätte er bei gemischten Größen, etwa Zeitungsseiten neben Briefen. Die Datei könnte ihn später als weitere Zeile aufnehmen.

**Abschalten löscht die Liste.** So hat es der Nutzer entschieden: Mit `remember-files = false` soll auch nichts Altes liegen bleiben.

**Woran eine Datei erkannt wird:** am vollständigen Pfad. Relative Pfade, `..`, `/` statt `\` und die Vorsilbe `\\?\` ändern nichts, unter Windows auch Groß- und Kleinschreibung nicht. „Straße“ und „STRASSE“ bleiben zwei Dateien, wie im Dateisystem. Alles geschieht am Text des Pfads, ohne das Laufwerk zu fragen.

**Größe und Änderungszeit zählen nicht.** Ein neu erzeugtes PDF am selben Ort weiterzulesen, ist oft erwünscht. Gibt es die Seite nicht mehr, öffnet Blatt die letzte; ist sie kleiner geworden, endet die Stelle an ihrem Rand.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `spot` | Stelle im Dokument: aus einer Ansicht bestimmen, in jeder anderen wiederfinden | nein |
| `recent` | Liste, Dateiformat, Vergleich von Pfaden | nein |
| `history` | eigener Thread, der liest und schreibt | nein |
| `app/recent` | verbindet das mit Fenster und Dokument | ja |
| `ui/start-view.slint` | Startansicht mit Liste | – |

### Öffnen an der Stelle

`document::open` sucht die Stelle auf dem Thread, der das Dokument öffnet. Danach plant `start` den Zoom nach dieser Seite und gleich ihre Kacheln, bevor das Fenster steht. Seite 1 wird nie gerendert. Die Größe des Fensters steht manchmal erst nach dem ersten Bild fest; bis der Nutzer sich bewegt, hält Blatt deshalb die Stelle statt der Pixel fest (`App::fit_or_resume`).

Die Seite in der Liste, im Seitenfeld und in den Miniaturen ist dieselbe. „Zurück“ kennt nach dem Öffnen keine Stelle, und die Suche beginnt an der Stelle, die zu sehen ist.

### Schreiben

Der UI-Thread vermerkt nur, was geschieht. Er liest und schreibt keine Datei, auch nicht beim Start.

| Anlass | geschrieben wird |
| --- | --- |
| Datei geöffnet, Dokument gewechselt | nach einer Sekunde, damit das Öffnen die Platte für sich hat |
| Lesen | höchstens einmal je Minute, und nur, wenn sich die Stelle geändert hat |
| Entfernen, Löschen | sofort |
| Beenden | sofort; Blatt wartet darauf, das Fenster ist dann schon zu |

Nach einem Absturz fehlt also höchstens die letzte Minute.

### Zwei Fenster

Jedes Fenster schreibt keine ganze Liste, sondern Änderungen: „geöffnet“, „weitergelesen“, „entfernt“, „gelöscht“. Vor dem Schreiben liest es die Datei neu, führt seine Änderungen darauf aus und ersetzt sie in einem Schritt. Solange hält es eine Sperre auf `recent.lock`. „Weitergelesen“ bringt keinen Eintrag zurück, den ein anderes Fenster entfernt hat. Sind die Rechte falsch oder ist die Datei gerade nicht lesbar, wird sie nicht überschrieben; die Änderungen warten auf den nächsten Versuch.

## Messungen und Tests ändern nichts

Bisher schrieben `--bench`, `--startup` und der Pixeltest am Ende die Einstellungen; nur der Pixeltest benutzte dafür einen eigenen Ordner. Jetzt schreibt ein Messlauf weder `settings.txt` noch `recent.txt`. Er liest sie aber: Wer ein Dokument von vorn messen will, setzt `APPDATA` auf einen eigenen Ordner.

`--startup` geht jetzt auch ohne Datei und nennt die oberste Seite des ersten Bildes.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, maximiertes Fenster, Release-Build mit LTO. „Vorher“ ist `755793e`, beide Programme abwechselnd. Median, in Klammern kleinster und größter Wert. „Neu“ hat immer 200 Dokumente in `recent.txt`.

### Start

`--startup`, je 11 Läufe nach einem verworfenen:

| | erstes Bild | scharf | Fenster sichtbar | privater Speicher |
| --- | --- | --- | --- | --- |
| `irs-p17-2023`, vorher, Anfang | 241 ms (232–272) | 241 ms | 265 ms | 166 MB |
| neu, Anfang | 243 ms (230–266) | 243 ms | 265 ms | 166 MB |
| neu, Seite 71 | 251 ms (245–303) | 251 ms | 275 ms | 188 MB |
| Haushaltsanhang, vorher, Anfang | 244 ms (231–254) | 244 ms | 270 ms | 172 MB |
| neu, Anfang | 241 ms (229–261) | 241 ms | 266 ms | 172 MB |
| neu, Seite 650 von 1.298 | 254 ms (238–265) | 254 ms | 278 ms | 196 MB |
| Zeitung von 1890, vorher, Anfang | 242 ms (236–260) | 364 ms (358–395) | 267 ms | 194 MB |
| neu, Anfang | 240 ms (236–254) | 365 ms (356–374) | 264 ms | 194 MB |
| neu, Seite 15 | 244 ms (236–270) | 813 ms (802–840) | 268 ms | 225 MB |

- **Vom Anfang** startet Blatt so schnell wie vorher.
- **An einer Stelle in der Mitte** zeigt schon das erste Bild diese Stelle. Es kommt etwa 10 ms später als das erste Bild am Anfang, vermutlich weil dort zwei volle Seiten zu sehen sind statt einer Titelseite.
- **Die Zeitung** besteht aus großen gescannten Bildern. Wie lange sie bis zur Schärfe braucht, hängt an der Seite, nicht am Merken: am Anfang der Seiten 2 und 5 rund 320 ms, am Anfang von Seite 15 rund 585 ms, dort mitten auf der Seite mit zwei Bildern in der Ansicht rund 810 ms. Auch Seite 1 braucht 615 ms, wenn unten schon Seite 2 zu sehen ist.

Ohne Datei:

| | erstes Bild | Fenster sichtbar |
| --- | --- | --- |
| vorher (11 Läufe) | 230 ms (223–239) | 250 ms |
| neu, leere Liste | 229 ms (219–245) | 249 ms |
| neu, volle Liste | 236 ms (225–247) | 260 ms |
| vorher (30 Läufe) | 232 ms (219–268) | 256 ms |
| neu, volle Liste | 236 ms (220–251) | 260 ms |

Zehn Einträge zu zeichnen kostet also etwa 4 ms. Gelesen wird die Liste nebenher, während das Fenster entsteht.

### Scrollen, Zoomen, Beenden

`irs-p17-2023`:

| | vorher | nachher |
| --- | --- | --- |
| `--bench` (2 Läufe), alle Phasen | 120 Bilder/s, 0 bis 1 verpasst | 120 Bilder/s, 0 verpasst |
| Mittlere Arbeit je Bild | 0,46–0,60 ms | 0,47–0,64 ms |
| `--bench-zoom` (4 Läufe): scharf nach | 23 ms (22–28) | 24 ms (22–28) |
| `--bench-zoom`: verpasst | 7 (6–7) | 4,5 (4–7) |
| Privater Speicher am Ende von `--bench` | 451 MB | 452 MB |
| Beenden (14 Läufe) | 108 ms (101–124) | 119 ms (106–132) |

Beim Beenden kommen 11 ms dazu, gemessen vom Schließen bis zum Ende des Prozesses. Das Fenster ist da schon verschwunden. Das Programm ist von 22,54 auf 22,93 MB gewachsen (mit Feature `bench`).

## Pixeltest

Die drei Durchläufe beginnen jetzt auf den Seiten 1, 23 und 12, etwas unterhalb des Seitenanfangs. Der Test prüft, dass das erste Bild diese Seite zeigt und dass ein Messlauf `recent.txt` nicht ändert. Ergebnis: 0 falsche von 10.689 Bildern in 158 Sekunden.

## Geprüft

- **Tests:** gleiche Stelle bei gleichem Fenster, bei anderem Zoom und Fenster und auf 1.200 Seiten verschiedener Größe; kürzere und kleinere Dokumente; Dateiformat hin und zurück mit Umlauten, Prozentzeichen und ungültigem Unicode; Schreibweisen von Pfaden; kaputte, fremde und unlesbare Dateien; acht Fenster, die zugleich schreiben; der erste Auftrag an den Renderer gilt der gemerkten Seite
- **Im Fenster, über Fensternachrichten:** Liste mit Maus und Tastatur, auch in einem 620 × 360 großen Fenster mit langen Namen; Menü mit gleichen Namen und „&“ im Namen; Öffnen über Liste, Menü, Dialog und Kommandozeile (vollständig, relativ, andere Schreibweise, `\\?\`); andere Fenstergröße und anderer Zoom, „Ganze Seite“ und „Seitenbreite“; Entfernen über Kreuz, Entf und Meldung; Löschen in Startansicht und Menü; fehlendes Laufwerk, fehlende Datei, ersetzte Datei mit weniger Seiten; zwei Fenster gleichzeitig; kaputte `recent.txt`; abgeschaltet
- **Unerreichbarer Server in der Liste:** Während Blatt noch wartet, öffnet sich eine andere Datei in 0,16 s, und Beenden dauert nicht länger.
- **Hilfstechnik:** Rollen, Namen und angewählter Eintrag über UI Automation abgelesen
- **Aussehen:** dunkel; hell mit einer Wegwerf-Variante, die das helle Aussehen erzwingt

## Bekannte Lücken

- **Ablegen aus dem Explorer** ist mit der Liste nicht ausprobiert. Es benutzt denselben Aufruf wie die Liste.
- Kein echter Screenreader. Linux und macOS sind nicht übersetzt; dort unterscheidet Blatt Groß- und Kleinschreibung, auch wenn das Dateisystem von macOS es nicht tut.
- **Zwei Wege zur selben Datei** gelten als zwei Dateien: Laufwerksbuchstabe und Netzwerkpfad, Verknüpfungen im Dateisystem, kurze Namen wie `BERICH~1.PDF`.
- **Meldet sich der Nutzer von Windows ab**, während Blatt läuft, wird vermutlich nicht mehr geschrieben. Es fehlt dann höchstens die letzte Minute.
- Eine schon offene Startansicht zeigt Dateien, die ein anderes Fenster öffnet, erst nach der nächsten eigenen Änderung.
- Die Seitenzahl in der Liste ist die laufende Nummer, nicht der Seitenname des Dokuments („iv“).
- Zum Abschalten gibt es keinen Schalter im Fenster, nur die Zeile in `settings.txt`.
- „Clear list“ fragt nicht nach und lässt sich nicht zurücknehmen.
- Auswahl, Suche und aufgeklappte Gliederung merkt sich Blatt nicht.
