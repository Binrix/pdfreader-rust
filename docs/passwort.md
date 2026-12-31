# Passwortabfrage

Stand: 31. Dezember 2026 · Schritt 19 aus dem [Fahrplan](fahrplan.md), die Prüfung des Eigentümers neu mit [Schritt 28](verschluesselt-speichern.md)

Braucht eine PDF ein Passwort, fragt Blatt danach und öffnet sie. Bisher gab es nur eine Meldung.

Kurzfassung: Die Abfrage erscheint auf jedem Weg, auch beim Programmstart. Mit dem richtigen Passwort geht alles wie bei jeder anderen Datei. Wer das Passwort des Eigentümers kennt, darf auch drucken und kopieren, wenn das Dokument es sonst verbietet; mit dem Benutzerpasswort gelten die Verbote weiter. Blatt speichert das Passwort nirgends. Dateien ohne Passwort öffnen so schnell wie vorher.

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Passwort bestätigen | Enter oder „Open“ |
| Abbrechen | Esc oder „Cancel“ |
| Zwischen Feld und Knöpfen wechseln | Tab, Umschalt+Tab |

- **Wann gefragt wird:** auf jedem Weg, auf dem eine Datei in Blatt kommt, also Dateidialog, Ablegen, Startansicht, Menü „Open recent“ und Kommandozeile. Nur wenn sich die Datei ohne Passwort nicht öffnet.
- **Der Dialog** nennt den Namen der Datei. Der Cursor steht schon im Feld, die Eingabe erscheint als Punkte. Kopieren und Ausschneiden gehen dort nicht, Einfügen geht.
- **Falsches Passwort:** Der Dialog bleibt offen und sagt „This password is wrong. Try again.“ Die Eingabe ist markiert, Tippen ersetzt sie.
- **Abbrechen** führt dorthin zurück, wo man vorher war: zum offenen Dokument an derselben Stelle oder zur Startansicht. Eine Meldung kommt nicht.
- **Klicks neben den Dialog** tun nichts, anders als im Über-Dialog. Sonst wäre das Getippte weg.
- **Eine andere Datei während der Abfrage** (Ablegen geht auch dann) ersetzt sie. Braucht auch die ein Passwort, beginnt ihr Feld leer.
- **Große Dokumente:** Dauert das Öffnen länger als 0,3 s, steht „Opening…“ unter dem Feld. Abbrechen geht auch dann sofort.
- **Beim nächsten Öffnen** fragt Blatt wieder, auch bei derselben Datei.

## Benutzer und Eigentümer

Eine verschlüsselte PDF hat zwei Passwörter. Das eine ist für die Leser, das andere für den Eigentümer, der laut PDF-Standard alles darf.

| Geöffnet mit | Druck- und Kopierverbote |
| --- | --- |
| keinem Passwort | gelten, wie bisher |
| Benutzerpasswort | gelten |
| Eigentümerpasswort | aufgehoben |
| einem Passwort, das beides ist | aufgehoben |

Was die Verbote bedeuten, steht in [textauswahl.md](textauswahl.md#kopierverbot).

**Ein Passwort für beides:** Vergibt jemand nur ein Benutzerpasswort, setzen viele Programme es auch als Eigentümerpasswort ein. Bis zu AES mit 128 Bit schreibt der Standard das so vor. Die Verbote einer solchen Datei halten dann niemanden auf, der sie öffnen kann. Blatt richtet sich danach, denn das Passwort ist nachweislich das des Eigentümers.

### Woher Blatt weiß, welches gepasst hat

hayro probiert beide Passwörter und sagt nicht, welches gepasst hat. Blatt prüft deshalb selbst, und zwar nur gegen das des Eigentümers. Es schließt nie aus „nicht das des Benutzers“ auf den Eigentümer. Fehlt etwas oder ist es ungewöhnlich, gilt das Verbot.

| Verschlüsselung | Prüfung |
| --- | --- |
| RC4 mit 40 bis 128 Bit, AES-128 (Revision 2 bis 4) | Das Eigentümerpasswort entschlüsselt das Benutzerpasswort, und das muss zur Datei passen (Algorithmus 7 in ISO 32000-2) |
| AES-256 (Revision 5 und 6) | Der Hash des Passworts muss zum Eintrag des Eigentümers passen (Algorithmus 2.A) |

Die Regeln stehen in `blatt-crypt`, dieselben braucht Blatt zum Speichern. MD5, RC4, SHA-2 und AES kommen seit Schritt 28 aus Bibliotheken, siehe [verschluesselt-speichern.md](verschluesselt-speichern.md#pakete). Vorher standen MD5 und RC4 selbst geschrieben in `blatt-text`, und für AES-256 half ein Umweg über hayro.

**Wann:** erst beim Drucken oder Kopieren, auf deren Threads, und nur wenn das Dokument etwas verbietet.

## Sicherheit

- **Nicht gespeichert:** Das Passwort steht weder in `settings.txt` noch in `recent.txt`. In die Liste der zuletzt geöffneten Dateien kommt nur, was dort für jede Datei steht.
- **Nicht ausgegeben:** `PdfFile` hält Datei und Passwort zusammen. Seine `Debug`-Ausgabe nennt nur die Größe der Datei, nicht einmal, ob es ein Passwort gibt. Ein `Display` gibt es nicht. Keine Meldung enthält das Passwort, auch nicht das falsche.
- **Hilfstechnik** erfährt, dass es ein Passwortfeld ist, und bekommt statt des Textes Punkte. Vorgelesen wird es also nicht.
- **Wie lange es lebt:** solange das Dokument offen ist oder gedruckt wird. Der Druck braucht es selbst, weil er weiterläuft, wenn man eine andere Datei öffnet. Ein falsches Passwort behält Blatt nur im Feld, bis der Dialog zugeht.
- **Speicher wird nicht überschrieben.** Nach dem Schließen gibt Blatt den Speicher frei, löscht ihn aber nicht vorher. hayro und Slint halten eigene Kopien, an die Blatt nicht herankommt. Wer den Speicher eines laufenden Programms lesen kann, findet dort ohnehin auch das entschlüsselte Dokument.

## Aufbau

| Modul | Aufgabe | Slint-Typen |
| --- | --- | --- |
| Crate `blatt-file` | `PdfFile`: die Bytes einer Datei und ihr Passwort | nein |
| `document` | `open` meldet `Message::Locked`, `unlock` versucht ein Passwort | nein |
| `openings` | Nummer der letzten Öffnung und die Datei, die auf ihr Passwort wartet | nein |
| `app/password` | verbindet das mit dem Fenster | ja |
| `PasswordDialog` in `ui/panels.slint` | der Dialog | – |
| Crate `blatt-crypt` | ist es das Passwort des Eigentümers? | nein |

**Eine Datei und ihr Passwort sind ein Wert.** Blatt öffnet ein Dokument mehrmals aus denselben Bytes: für die Anzeige, für Text und Suche, zum Drucken und noch einmal, wenn hayro an einer Seite abstürzt. Alle Stellen nehmen jetzt ein `PdfFile`, auch der Trait `Renderer` und damit PDFium. Bytes allein nimmt keine mehr an, das Passwort lässt sich also nicht vergessen. Die Crate steht ganz unten und hängt von nichts ab. So bleibt `blatt-text` unabhängig vom Renderer.

**Ablauf:** Der Thread, der die Datei öffnet, liest sie und versucht es ohne Passwort. Meldet hayro, dass eines fehlt, kommt die gelesene Datei mit `Message::Locked` zurück. Ein Versuch öffnet dieselben Bytes auf einem neuen Thread, ohne noch einmal zu lesen. Ist das Passwort falsch, kommt sie wieder zurück.

**Alte Antworten:** Jede Öffnung hat eine Nummer, und nur die letzte zählt. Abbrechen verbraucht ebenfalls eine. Kommt ein Dokument erst danach an, verfällt es.

**Fokus:** `Modal` schaltet alles hinter einem Dialog ab. Verlangt Slint den Fokus für etwas Abgeschaltetes, springt er zum nächsten Element, das ihn nimmt, und das kann mitten im Dialog liegen. Die Startansicht holt ihn deshalb erst wieder, wenn der Dialog zu ist.

## Messwerte

Core i9-12900KF, RTX 5090, 2560×1440, 100 % Skalierung, Fenster 1000×900 Pixel, Release-Build mit LTO. „Vorher“ ist `a62300d`, beide Programme abwechselnd. Median, in Klammern kleinster und größter Wert.

**Start mit einer Datei ohne Passwort**, `--startup`, je 40 Läufe:

| | vorher | nachher |
| --- | --- | --- |
| `irs-p17-2023`: erstes Bild, scharf | 147 ms (142–168) | 148 ms (138–169) |
| Fenster sichtbar | 161 ms (152–195) | 161 ms (153–195) |
| Speicher, privat | 123 MB (121–125) | 123 MB (120–124) |
| `pdfjs-tracemonkey`: erstes Bild, scharf | 147 ms (141–179) | 146 ms (142–163) |
| Fenster sichtbar | 161 ms (155–194) | 160 ms (156–174) |
| Speicher, privat | 112 MB (110–117) | 114 MB (110–118) |

Das Programm ist von 23,9 auf 24,1 MB gewachsen (mit Feature `bench`).

**Passwort prüfen**, Median aus 21 Läufen, vor Schritt 28; die Werte danach stehen in [verschluesselt-speichern.md](verschluesselt-speichern.md#messwerte):

| Verschlüsselung | Öffnen, 2 bis 30 Seiten | Eigentümer erkennen |
| --- | --- | --- |
| RC4, 40 Bit | 0,2 ms | 0,004 ms |
| RC4, 128 Bit, und AES-128 | 0,1 ms | 0,04 ms |
| AES-256, Revision 5 | unter 0,1 ms | 0,01 ms |
| AES-256, Revision 6 | 6 ms | 6 bis 11 ms |

Revision 6 rechnet mit Absicht lange, damit sich Passwörter schlechter durchprobieren lassen. Das Erkennen fällt bei jedem Kopieren an, auf dessen Thread.

## Geprüft

- **Testdateien:** `tools/make-locked-pdfs.ps1` schreibt für jede Art der Verschlüsselung eine Datei, mit den Hashes und dem AES von .NET und dem RC4 von Windows. Ein Fehler in hayro oder Blatt kann sich also nicht hinter demselben Fehler im Test verstecken. Der PDF-Leser von Windows öffnet die Dateien bis Revision 5 mit beiden Passwörtern und lehnt falsche ab. Revision 6 kennt er nicht, auch nicht bei Dateien von qpdf.
- **Tests:** falsches, leeres und richtiges Passwort, Umlaute und `€`, Benutzer- und Eigentümerpasswort, je für RC4 mit 40 und 128 Bit, AES-128 und AES-256 in beiden Fassungen; ein Passwort für beides; beschädigte Dateien; Seiten, Text, Suche, Gliederung, Seitennamen und Links; Kopieren und Drucken mit beiden Passwörtern; Wiederöffnen nach einer Seite, die den Renderer mitnimmt; Abbrechen, eine andere Datei während der Abfrage, zweimal Enter; dass `Debug` und Fehlermeldungen das Passwort nicht nennen.
- **Dateien von qpdf** aus dem Korpus: `qpdf-rc4-128-user-password` öffnet mit `view` und mit `master`, nur mit `master` ohne Verbote. Ebenso erkennt Blatt `master` in `qpdf-rc4-40-owner`, `qpdf-rc4-128-owner` und `qpdf-aes-256-owner`.
- **Im Fenster**, über Fensternachrichten und UI Automation: Start mit einer geschützten Datei, Liste in der Startansicht, Dateidialog mit offenem Dokument; falsches Passwort, danach das richtige mit Umlaut; Abbrechen mit Esc, mit dem Knopf und während ein Passwort geprüft wird; Fokus davor, darin und danach; Tab und Umschalt+Tab; eine zweite geschützte Datei während der Abfrage; abgeschaltete Tasten hinter dem Dialog; das kleinste Fenster (620 × 320) mit einem Namen von 123 Zeichen; eine Datei mit 200.000 Seiten, die lange genug für „Opening…“ braucht; Miniaturen, Gliederung, Link, Suche und Trefferliste; beide Verbote mit dem Benutzerpasswort; der Druckdialog mit dem Eigentümerpasswort; der Über-Dialog wie bisher.
- **Aussehen:** dunkel; hell mit einer Wegwerf-Variante, die das helle Aussehen erzwingt; dabei auch der Software-Renderer
- **Gespeicherte Dateien** und Ausgaben nach diesen Läufen durchgesehen: kein Passwort.
- **Pixeltest:** bestanden, alle drei Durchläufe.
- **Druck** einer AES-256-Datei mit „Microsoft Print to PDF“, als Test auf Anforderung:

```powershell
cargo test --release -p blatt-print --test windows -- --ignored a_locked_document
```

Nachsehen, was eine Datei mit einem Passwort erlaubt:

```powershell
cargo run --release -p blatt-text --example permissions -- --password geheim datei.pdf
```

## Bekannte Lücken

**Nicht geprüft**

- Ablegen einer geschützten Datei mit der Maus. Es nimmt denselben Weg wie die Liste und der Dateidialog.
- Ein echter Screenreader. Geprüft ist, was UI Automation meldet.
- Kopieren mit dem Eigentümerpasswort bis in die echte Zwischenablage; im Test geht es bis kurz davor.
- PDFium mit Passwort. Der Code ist da, der Test dazu läuft nur mit der Bibliothek.
- Linux und macOS

**Fehlt**

- **Eigentümerpasswort nachreichen:** Eine Datei, die sich ohne Passwort öffnet, aber etwas verbietet, fragt nicht. Ihr Eigentümer kommt in Blatt also nicht an seine Rechte. Möglicher nächster Schritt: ein Knopf im Hinweis „does not allow printing“, der denselben Dialog öffnet. Die Prüfung dafür gibt es schon.
- Das Passwort beim Tippen anzeigen, ein Hinweis auf die Feststelltaste
- Dateien, die mit einem Zertifikat statt einem Passwort verschlüsselt sind. Sie werden wie bisher mit einer Meldung abgelehnt.

**Aufgefallen**

- **Beschädigt und geschützt zugleich:** Muss hayro eine Datei reparieren, meldet es ein fehlendes Passwort als beschädigte Datei. Blatt sagt dann „The file is damaged“ und fragt nicht, obwohl sie sich mit dem Passwort öffnen ließe.
- **Alte Dateien mit falsch kodierten Umlauten:** Bis AES-128 verlangt der Standard PDFDocEncoding. Manche Programme haben Umlaute stattdessen als UTF-8 verschlüsselt. Bei solchen Dateien lehnt Blatt das richtige Passwort ab.
- **Beschädigte Dateien bis AES-128:** Ist das Ende der Datei kaputt, fehlt Blatt ein Teil für die Prüfung des Eigentümers. Die Verbote gelten dann auch für ihn.
