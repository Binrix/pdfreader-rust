# Links

Stand: 24. Dezember 2026 · nach Schritt 7 aus dem [Fahrplan](fahrplan.md)

In `crates/blatt-app` lassen sich Links in PDF-Dokumenten jetzt anklicken: Sprünge im Dokument, Webadressen und Mailadressen. Nach einem Sprung geht es mit Alt+Pfeil links zurück.

Kurzfassung: Öffnen darf ein Dokument nur `http`, `https` und `mailto`, und das Ziel steht vor dem Klick unten im Fenster. Nachzusehen, was unter der Maus liegt, dauert im Mittel 2 bis 3 µs, auch auf Seiten mit über 200 Links. Start, Scrollen, Zoomen und Auswählen sind so schnell wie vorher.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Link folgen | Klick; über einem Link wird der Mauszeiger zur Hand |
| Ziel ansehen | Maus über den Link halten; Web- und Mailadressen stehen unten links |
| Adresse kopieren | Rechtsklick auf den Link, „Copy link address“ |
| Zurück, vor | Alt+Pfeil links, Alt+Pfeil rechts |
| Text eines Links auswählen | ziehen, Doppelklick, Dreifachklick, Umschalt+Klick, wie überall; Doppel- und Dreifachklick öffnen dabei eine Adresse |

- **Ein Klick** ist Drücken und Loslassen auf demselben Link, ohne dass dabei Zeichen ausgewählt wurden. Zittert die Hand dabei um höchstens 4 Pixel, bleibt es ein Klick.
- **Doppelklick:** Er wählt das Wort aus. Weil der erste Klick noch nicht weiß, ob ein zweiter kommt, folgt schon er dem Link: Ein Sprung im Dokument wird beim zweiten Klick zurückgenommen. Eine Web- oder Mailadresse öffnet sich trotzdem, aber nur einmal. Der Nutzer hat so entschieden, weil sonst jeder einzelne Klick 0,5 s warten müsste. Wer Text einer Adresse auswählen will, ohne sie zu öffnen, zieht oder nimmt Umschalt+Klick.
- **Zurück und vor** merkt sich je Richtung 100 Stellen. Dazu gehören Sprünge aus Links, Gliederung, Seitenfeld und per Klick auf eine Miniatur. Nicht dazu gehören Blättern mit Tasten (auch in den Miniaturen), Pos1/Ende und das Weiterschalten der Suche mit F3. Ein Sprung aus der [Trefferliste](trefferliste.md) gehört dazu.
- **Die Anzeige unten** weicht nach rechts aus, wenn der Link selbst dort liegt. Bei Sprüngen im Dokument erscheint sie nicht.
- **Früher Klick:** Sind die Links der Seite noch nicht gelesen, wartet der Klick höchstens eine Sekunde. Er verfällt auch, wenn sich die Ansicht bewegt oder wieder gedrückt wird.

## Welche Adressen ein Dokument öffnen darf

Dem Dokument wird nicht vertraut. Nur ein Klick öffnet etwas, nie das Laden, Zeigen oder Kopieren. Die Regel steht in `address.rs`:

1. **Positivliste:** `http`, `https` und `mailto`, in beliebiger Groß- und Kleinschreibung. Alles andere wird abgelehnt: `file:`, `javascript:`, `data:`, `ftp:`, eigene Protokolle, Laufwerks- und UNC-Pfade, Adressen ohne Angabe der Art (`www.example.org`).
2. **Steuerzeichen**, auch Zeilenumbrüche und Tabulatoren, führen zur Ablehnung. Browser würden sie stillschweigend entfernen, aus `java⏎script:` würde so ein gültiges Protokoll.
3. **Benutzername vor dem Server** (`https://bank.example@boese.example`) führt zur Ablehnung. In einem PDF hat so etwas kaum einen anderen Zweck als zu täuschen.
4. **Mail-Links** dürfen Empfänger (`to`, `cc`, `bcc`), Betreff und Text vorgeben, sonst nichts. Manche Mailprogramme hängen sonst über `attach=` eine Datei des Nutzers an.
5. **Länge:** höchstens 2.048 Bytes. Windows öffnet nichts über 2.083.

Was übrig bleibt, wird in die Form gebracht, die auch Browser daraus machen, und **genau diese Form wird angezeigt, kopiert und geöffnet**. Ähnlich aussehende Buchstaben fallen damit auf (`аpple.com` mit kyrillischem а wird zu `xn--pple-43d.com`). Die Form enthält nur Zeichen aus RFC 3986, also keine Anführungszeichen, Leerzeichen oder Rückstriche, aus denen ein Programm dahinter eine zweite Angabe lesen könnte.

**Anzeige:** Bei langen Servernamen fehlt der Anfang, nie das Ende, denn das Ende sagt, wem der Server gehört: `https://…login.boese.example/`. Abgelehnte Adressen erscheinen als „Blocked: …“, unsichtbare und umkehrende Zeichen darin als �. Ein Klick darauf zeigt den Grund als Hinweis.

**Aktionen:** `Launch`, `GoToR`, `GoToE` und JavaScript führt Blatt nicht aus, sondern sagt es. Ausgeführt werden nur `NextPage`, `PrevPage`, `FirstPage` und `LastPage`, sie werden beim Lesen zu gewöhnlichen Sprüngen.

Im Korpus liegen 878 Web- und Mailadressen in 11 Dateien. Die Regel lehnt keine davon ab.

### Womit geöffnet wird

| Weg | Urteil |
| --- | --- |
| `open` 5.4.5 mit `shellexecute-on-windows` | **gewählt.** Ein einziger Aufruf von `ShellExecuteExW` mit der Adresse als eigenem Wert. Keine Kommandozeile, kein zweiter Versuch. Unter Windows kommt nur `dunce` dazu. |
| `open` ohne dieses Merkmal | Startet eine PowerShell mit der Adresse. Deshalb steht in der `Cargo.toml` eine Warnung. |
| `webbrowser` 1.2.8 (steckt in Slint) | Sucht das Programm für `http` und startet es immer, auch für `mailto:`. Mail-Links landen also im Browser statt im Mailprogramm. |
| `opener` 0.9.0 | Auch `ShellExecuteW`. Scheitert das, versucht es die Adresse noch einmal als Dateipfad. |
| `cmd /c start` | Zeichen wie `&` und `^` hätten eine Bedeutung. |

`url` 2.5.9 zerlegt die Adressen nach denselben Regeln wie Browser und steckt durch Slint schon im Programm. Keine der Crates hat ein Build-Skript oder lädt Binärdateien. Eigenes `unsafe` ist nicht nötig. Geöffnet wird auf einem eigenen Thread, weil Windows sich dabei Zeit lassen kann.

Programme mit dem Feature `bench` öffnen nichts, sie schreiben `OPEN <Adresse>` auf die Standardausgabe. So lassen sich Links prüfen, ohne dass ein Browser aufgeht.

### Fragen andere Programme vorher nach?

- **Acrobat** kann vor der Verbindung zu einer Website warnen, mit „für diese Website merken“ und eigenen Listen ([Anleitung](https://helpx.adobe.com/acrobat/current/allow-or-block-links-internet.html)).
- **SumatraPDF** hat ab Werk dieselbe Positivliste, `http,https,mailto` ([Anleitung](https://www.sumatrapdfreader.org/docs/Hyperlinks)). Eine Nachfrage beschreibt die Anleitung nicht.
- **Chrome, Edge und Firefox** öffnen Weblinks aus PDFs ohne Nachfrage und zeigen das Ziel vorher an (nach allgemeiner Kenntnis, nicht nachgeprüft).

Blatt fragt nicht. Ob es das soll, ist offen.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `blatt-text`, `nav` | liest Links: Flächen, Ziel, benannte Aktionen | nein |
| `address` | Regel für Adressen, Anzeige, Öffnen | nein |
| `links` | Links einer Seite: welcher liegt unter der Maus, was tut er | nein |
| `trail` | Stellen für Zurück und Vor | nein |
| `page_texts` | der Seiten-Thread liest Links zusammen mit dem Text | nein |
| `app/links` | verbindet das mit Fenster, Maus und Tasten | ja |

- **Lesen:** `PageReader` liefert Text und Links einer Seite in einer Nachricht. Adressen sind dann schon geprüft. Der UI-Thread liest und zerlegt nichts. Links zählen zu den 16 MB je Dokument, die der Speicher für Seiten hat. Eine Seite hat höchstens 10.000 Flächen, eine Adresse höchstens 4 KB.
- **Abfrage:** `PageLinks::at` geht die Flächen der Seite von oben nach unten durch. Der Mauszeiger kommt weiter aus einer einzigen Abfrage (`pointed-at`), jetzt mit drei Antworten. Text für die Anzeige entsteht nur, wenn die Maus auf einen anderen Link kommt.
- **Springen:** Links, Gliederung, Miniaturen und Seitenfeld benutzen `App::jump_to` und damit `Scroller::go_to_place`.
- **Mehrzeilige Links:** Hat ein Link `/QuadPoints`, gelten nur diese Flächen, soweit sie in seinem `/Rect` liegen. Ein Rechteck um zwei Zeilen würde sonst Text davor und danach zum Link machen. Im Korpus sind alle 6.403 Listen leer, dann gilt `/Rect`.
- **Kein Link** ist, was kein Ziel hat, auf eine fehlende Seite zeigt, keine Fläche hat, außerhalb der sichtbaren Seite liegt oder als versteckt markiert ist (`Hidden`, `NoView`). Es verdeckt auch keinen Link darunter. Sonst gilt bei Überlappung der oberste.
- **Neues Dokument:** Stellen, wartende Klicks und die Anzeige werden vergessen.

## Messwerte

Ryzen 5 2600X, RX 580, 2560×1440 bei 120 Hz, 125 % Skalierung, maximiertes Fenster, Release-Build mit LTO. „Vorher“ ist `a0e97bc`, beide Programme abwechselnd. Median, in Klammern kleinster und größter Wert. Am Rechner wurde nebenher gearbeitet, die übrige Last lag bei 2 bis 36 %.

### Vergleich mit vorher

| | `irs-p17-2023` vorher | nachher | Haushaltsanhang vorher | nachher |
| --- | --- | --- | --- | --- |
| Erstes Bild, scharf (11 Läufe) | 316 ms (291–428) | 312 ms (275–396) | 318 ms (291–370) | 304 ms (275–335) |
| Fenster sichtbar | 349 ms (316–532) | 341 ms (296–443) | 351 ms (319–393) | 336 ms (300–370) |
| Privater Speicher nach dem Start | 171 MB | 171 MB | 177 MB | 176 MB |
| `--bench`: Läufe | 5 | 5 | 3 | 3 |
| Scrollen, 1,5 px/pt: verpasst | 0 (0–0) | 0 (0–3) | 0 (0–0) | 0 (0–1) |
| Scrollen, 2,93 px/pt: verpasst | 1 (0–1) | 0 (0–0) | 0 (0–0) | 0 (0–1) |
| Schnelles Scrollen: verpasst | 0 (0–1) | 0 (0–1) | 1 (1–2) | 2 (0–2) |
| Mittlere Arbeit je Bild, alle Phasen | 0,6–0,8 ms | 0,6–0,8 ms | 0,6–0,7 ms | 0,5–0,7 ms |
| Privater Speicher am Ende | 448 MB (446–453) | 446 MB (446–447) | 456 MB (452–457) | 453 MB (452–459) |
| `--bench-zoom`: scharf nach | 27–28 ms | 24–27 ms | 20–23 ms | 21–23 ms |

Bildrate in allen Phasen von `--bench`: 119,4 bis 120,1 im Median, vorher 119,7 bis 120,1. `--bench-select` liegt in allen Phasen gleichauf (119,0 bis 120,5 Bilder/s, vorher 119,2 bis 120,2; mittlere Arbeit höchstens 0,1 ms auseinander).

**Verpasste Bilder beim Zoomen** (`--bench-zoom`, `irs-p17-2023`) sahen zuerst schlechter aus: 14 statt 5 bei drei Läufen, 17 statt 12 bei neun. Eine Gegenprobe mit je acht Läufen in einer Reihe zeigt keinen Unterschied, und schon dasselbe Programm streut so stark:

| Programm | verpasst von rund 770 Bildern |
| --- | --- |
| vorher | 7 (3–9) |
| dasselbe noch einmal | 6,5 (3–14) |
| nachher | 7,5 (4–13) |
| nachher, ohne Abfrage unter der Maus | 7 (6–14) |
| nachher, ohne Links zu lesen und ohne Abfrage | 8 (2–11) |

Warum die ersten beiden Reihen auseinanderlagen, ist nicht geklärt. Verpasst werden vor allem Bilder, in denen rund 33 Kacheln auf einmal zur GPU gehen; die Rechenzeit des UI-Threads ist in allen Reihen gleich.

### Abfrage unter der Maus

`--bench-links` mit `irs-p17-2023`, der Datei mit den meisten Links im Korpus (2.978, bis zu 238 auf einer Seite), 1.000 Mauspositionen je Sekunde, 3 Läufe. Gemessen ist beides zusammen, was je Position anfällt: Zeiger bestimmen und Anzeige nachführen.

| | Mittel | 99 % unter | längste | Bilder/s | verpasst |
| --- | --- | --- | --- | --- | --- |
| 113 % | 2,7 µs (2,4–3,0) | 11 µs | 29 µs (17–65) | 120,0 | 0 |
| 50 % | 2,4 µs (2,3–2,8) | 7,5 µs | 23 µs (13–50) | 120,1 | 0 |
| 25 % | 2,4 µs (2,3–3,2) | 7,5 µs | 48 µs (14–390) | 120,0 | 0 (0–4) |
| Scrollen mit der Maus im Dokument | – | – | – | 120,0 | 0 (0–1) |

Bei 1.000 Mausmeldungen je Sekunde sind das rund 0,3 % eines Kerns.

### Links lesen

Auf dem Seiten-Thread, je Seite im Mittel und höchstens: `irs-p17-2023` 0,09 und 0,85 ms, `irs-i1040gi-2023` 0,01 und 0,62 ms, `arxiv-maidr` 0,02 und 0,09 ms. Text zu lesen dauert 2 bis 9 ms. Einmal je Dokument kommen die benannten Ziele dazu, bei `irs-p17-2023` 9 ms; die Gliederung braucht sie ohnehin.

Das Programm ist von 22,43 auf 22,55 MB gewachsen (mit Feature `bench`).

## Pixeltest

Die Testseiten haben jetzt Links, und der Ablauf fährt mit der Maus darüber, klickt, springt und geht zurück. Die Fläche der Anzeige wird nicht verglichen, alles daneben schon. Der Test schlägt fehl, wenn sie nie zu sehen war (Zeile `TARGETS`).

Ergebnis: 0 falsche von 9.846 Bildern, in 918 davon war die Anzeige zu sehen. Der Test dauert jetzt 160 Sekunden.

**Nachtrag vom 29. Dezember 2026:** Der Test verlangt, dass die Anzeige in mehr als 50 Bildern zu sehen ist. Auf einem Rechner mit 100 % Skalierung waren es im ersten Durchlauf nur etwa 40. Wo das Dokument beim Teil mit den Links steht, hing von allen Schritten davor ab und damit von der Skalierung und vom Tempo der Suche; bei zwei von drei Zoomstufen lag dort kein Web-Link unter der Maus. Jetzt springt der Ablauf vorher auf eine feste Seite, auf der bei jeder der drei Stufen einer im Weg liegt, und er wartet auf das Ende der Suche, bevor er ans Ende der Trefferliste geht. Die Maus fährt außerdem langsamer, damit es auch bei 60 Hz genug Bilder sind. In sechs Läufen mit 60 bis 280 Hz und 100 bis 150 % Skalierung waren es 75 bis 469. Andere Bildraten als 280 Hz und andere Skalierungen als 100 % waren dabei nachgestellt.

## Geprüft

- **Tests:** die Regel für Adressen (Groß- und Kleinschreibung, Leerzeichen, Zeilenumbrüche, Unicode, Länge, Täuschungen, Anhänge an Mails), Links auf gedrehten und beschnittenen Seiten, mehrzeilige, überlappende, leere, verdrehte, versteckte und ziellose Links, Zurück und Vor, Kopieren mit einer eigenen Zwischenablage
- **Im Fenster, über Fensternachrichten:** Sprung, zurück und vor, Seitenfeld, Klick auf eine Miniatur, Doppel- und Dreifachklick, Umschalt+Klick, Ziehen ab einem Link, zitternder Klick, Loslassen neben dem Link, abgelehnte Adressen und Aktionen, beide Zeilen eines mehrzeiligen Links und die Wörter davor und danach, gedrehte Seite mit `/CropBox`, Ausweichen der Anzeige, Klick sofort nach einem Seitenwechsel
- **Kontextmenü im Fenster:** „Copy link address“ erscheint nur über einer Adresse. Angeklickt wurde der Eintrag nicht, um die Zwischenablage nicht zu ändern.

## Bekannte Lücken

- **Ob der Browser und das Mailprogramm wirklich aufgehen, ist nicht geprüft.** Geprüft ist, welche Adresse beim System ankäme.
- **Den Mauszeiger mit der echten Maus** hat noch niemand geprüft, weil am Rechner gearbeitet wurde. Geprüft ist nur, dass die Abfrage über Links „Link“ antwortet.
- Links lassen sich nicht mit der Tastatur erreichen, auch nicht mit einem Screenreader.
- Einträge der Gliederung, die auf eine Webadresse zeigen, öffnen weiterhin nichts.
- Adressen, die nur als Text auf der Seite stehen, sind keine Links.
- `www.example.org` ohne `https://` wird abgelehnt, nicht ergänzt. Auch die Grundadresse `/URI /Base` für relative Angaben gilt nicht.
- Vom Ziel eines Sprungs gilt nur die Stelle. Zoomangaben (`/Fit`, `/XYZ` mit Zoom) werden wie bei der Gliederung übergangen.
- Schräg stehende Links reagieren im ganzen Rechteck um sie herum.
- Vor- und Zurücktasten der Maus tun nichts.
- Linux und macOS: übersetzt und ausprobiert ist nur Windows. Dort öffnet `open` über `xdg-open` und `/usr/bin/open`.

## Nachmessen

```powershell
cargo run --release -p blatt-app --features bench -- --bench-links datei.pdf
```

Das fährt mit der Maus über Seiten kurz vor dem Ende des Dokuments; in `irs-p17-2023` ist das der Index mit bis zu 238 Links je Seite.
