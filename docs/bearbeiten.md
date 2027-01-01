# Bearbeiten 0.2: Plan

Stand: 1. Januar 2027 · beschlossen, gebaut sind Schritt 21 ([pdf-schreiben.md](pdf-schreiben.md)), 22 ([drehen-speichern.md](drehen-speichern.md)), 23 ([seiten-loeschen.md](seiten-loeschen.md)), 24 ([text-markieren.md](text-markieren.md)), 25 ([notizen.md](notizen.md)), 27 ([formulare.md](formulare.md)) und 28 ([verschluesselt-speichern.md](verschluesselt-speichern.md))

Mit 0.2 lassen sich in Blatt Seiten drehen, löschen, verschieben und einfügen, Text markieren, Notizen und Freihandlinien setzen, Formulare ausfüllen und alles in derselben PDF speichern.

Kurzfassung: Jede Änderung wird sofort zu ein paar Bytes, die hinten an die Datei angehängt werden. Aus genau diesen Bytes zeichnet Blatt die Seite neu. Was man sieht, ist also das, was gespeichert wird. Ein Versuch mit den 100 Testdateien zeigt, dass das ohne zweite PDF-Bibliothek geht. Gebaut wird in elf Schritten. Der zweite hat schon etwas Benutzbares geliefert: Seite drehen, rückgängig machen, speichern.

## Entscheidungen

Alle drei sind am 29. Dezember 2026 gefallen.

**1. Womit schreiben?** PDFs schreibt eigener Code auf hayro-syntax, die Kryptografie kommt aus fertigen Bibliotheken.

- **Warum nicht lopdf**, wie bisher im Konzept vorgesehen: Es wäre ein zweiter Parser neben hayro und kann beschädigte Dateien anders verstehen als die Anzeige.
- **Kein Verschlüsselungsverfahren schreiben wir selbst.** Woher sie kommen, steht in [verschluesselt-speichern.md](verschluesselt-speichern.md#pakete).
- **Der Preis:** Die Regeln des PDF-Standards, was womit verschlüsselt wird, müssen wir selbst umsetzen. lopdf bringt sie mit.

**2. Was passiert beim Speichern mit Gelöschtem?** Löschen heißt löschen: Es verschwindet wirklich aus der Datei.

- **Warum nicht nur anhängen:** Dann stünden gelöschte Seiten und alte Notizen weiter in der Datei und ließen sich zurückholen.
- **Wann Blatt neu schreibt:** sobald etwas gelöscht wurde, das beim Öffnen schon in der Datei stand. Überschriebener Text in Notizen und Formularfeldern zählt auch dazu. Sonst hängt es nur an.

**3. Kommt der Änderungsverlauf (wer hat was geändert) schon in 0.2?** Nein, später. Er ist standardmäßig aus, braucht eigene Einstellungen und eine eigene Ansicht, und nur Blatt kann ihn lesen. Der Kern dafür liegt schon in `blatt-doc`.

Alles Weitere richtet sich nach dem [Konzept](konzept.html).

## Bedienung

| Aktion | Eingabe |
| --- | --- |
| Bearbeiten ein- und ausschalten | E oder Knopf in der Leiste |
| Rückgängig, Wiederholen | Strg+Z, Strg+Y |
| Speichern, Speichern unter | Strg+S, Strg+Umschalt+S |
| Seiten drehen, löschen, verschieben | in den Miniaturen, auch mehrere auf einmal |
| Markieren | H, U, S oder Werkzeuge in der Leiste; oder erst Text auswählen und dann markieren |
| Notiz | N oder Werkzeug in der Leiste, dann auf die Seite klicken und schreiben. Gelesen wird auch ohne „Bearbeiten“ |
| Freihand | Werkzeug in der Leiste |
| Formular ausfüllen | ins Feld klicken, Tab geht zum nächsten |

- **Ungespeichertes** zeigt ein Punkt vor dem Dateinamen. Beim Schließen und beim Öffnen einer anderen Datei fragt Blatt: speichern, verwerfen oder abbrechen.
- **Formulare** gehen auch ohne den Bearbeiten-Modus. Wer ein Formular öffnet, will es ausfüllen.
- **Gedruckt** wird der Stand auf dem Bildschirm, auch ungespeichert.

## So funktioniert es

```
Datei beim Öffnen ──┐
                    ├─→ Anhang berechnen ─→ Bytes im Speicher ─→ hayro ─→ Bild
Liste der Änderungen┘                              └─→ Strg+S ─→ Datei
```

- **Zustand:** `blatt-doc` hält die Änderungen seit dem Öffnen: Reihenfolge und Drehung der Seiten, Anmerkungen, Feldwerte. Jede Änderung ist ein `Command`, wie heute schon beim Drehen, Löschen und Verschieben von Seiten. Rückgängig gibt es dadurch für alles, auch über das Speichern hinweg.
- **Anhang:** `blatt-pdf` berechnet daraus jedes Mal den ganzen Anhang neu. Er wächst also nicht mit jedem Klick und nicht mit jedem Strg+S.
- **Anzeige:** hayro öffnet die neuen Bytes. Neu gezeichnet werden nur die betroffenen Seiten. Bis das neue Bild da ist, bleibt das alte stehen, damit nichts flackert; auf einer gedrehten Seite dreht es sich mit. Während man zieht oder zeichnet, malt die Oberfläche selbst. Eine neue Markierung malt sie schon in das alte Bild, damit man auch bei Scans nicht wartet.
- **Speichern:** in eine zweite Datei daneben, dann austauschen. Bricht etwas ab, bleibt das Original heil. Vorher öffnet Blatt das Ergebnis noch einmal und vergleicht die Seitenzahl. Stimmt sie nicht, wird nicht gespeichert.

Zwei Schreibwege reichen für alles:

| Weg | Wann |
| --- | --- |
| **Anhängen** | Normalfall. Das Original bleibt Byte für Byte erhalten |
| **Neu schreiben** | nach dem Löschen, bei beschädigten Dateien und für „Bereinigt speichern“ |

## Geprüft

Ein Wegwerf-Programm mit gut 220 Zeilen hat beide Wege an den 100 Testdateien ausprobiert. Es liegt nicht im Repository, an seine Stelle ist das Werkzeug aus [pdf-schreiben.md](pdf-schreiben.md#selbst-nachmessen) getreten. Verglichen wurden die Bilder von hayro Pixel für Pixel und zur Gegenprobe die des PDF-Lesers von Windows.

**Anhängen:** auf jeder Datei eine Textmarkierung auf Seite 1, eine gedrehte Seite 1, und alle Seiten umgekehrt ohne die erste.

| Dateien | Ergebnis |
| ---: | --- |
| 82 | alle drei Änderungen richtig. Außerhalb der Markierung ist kein Pixel verändert, bei der Drehung stimmen die Seitenmaße, und die umsortierten Seiten gleichen dem Original (erste, mittlere und letzte) |
| 7 | Querverweise beschädigt, Anhängen nicht möglich |
| 6 | verschlüsselt, nicht versucht (Schritt 28) |
| 5 | öffnet Blatt ohnehin nicht oder nur mit Passwort |

- **Windows** öffnet 80 der 82 Originale und auch alle geänderten Fassungen davon, mit der richtigen Seitenzahl. Nach dem Umsortieren steht bei 77 die richtige Seite vorn, Pixel für Pixel. Bei den drei anderen zeichnet Windows schon die unveränderte Datei jedes Mal etwas anders. Die Markierung verändert auf 78 Seiten 0,8 bis 2 % der Pixel, erwartet sind bis zu 2 %. Von den übrigen zwei Seiten zeichnet Windows eine schwarz, wo die Markierung nicht auffallen kann, die andere gehört zu den drei schwankenden.
- **Gegenprobe:** Mit absichtlich eingebauten Fehlern fallen alle 82 Markierungen und alle 21 mehrseitigen Dateien durch. Der Vergleich findet Fehler also.

**Neu schreiben:** 94 von 95 lesbaren Dateien haben danach dieselbe Seitenzahl und auf der ersten, mittleren und letzten Seite dieselben Pixel, darunter sechs der sieben beschädigten. Die 95. ist eine abgeschnittene Datei, bei der hayro 3.120 statt höchstens 142 Seiten zählt; die Prüfung vor dem Speichern hält sie auf. Windows öffnet 89 der 94 Originale und auch deren neue Fassungen; 87 zeichnet es auf Seite 1 pixelgleich, die zwei anderen gehören zu den eben genannten drei.

**Zeit** von der Änderung bis zum Bild der Seite bei 72 dpi, mit den Kosten für das erneute Öffnen:

| | Anhang, Kopie, Öffnen | mit Zeichnen |
| --- | ---: | ---: |
| Median der 82 Dateien | 0,1 ms | 2,9 ms |
| 1.298 Seiten, 15 MB | 11,9 ms | 14,7 ms |
| Langsamste: Zeitschrift, gescannt, 18 MB | 6,0 ms | 167 ms |

76 der 82 Dateien bleiben unter 50 ms. In der App ist die Auflösung höher, das Zeichnen dauert dort also länger. Der Anhang für eine Markierung ist 0,7 bis 1,8 KB groß, der für 1.297 umsortierte Seiten 291 KB.

**Mit Schritt 21 gelöst:** Beim Neuschreiben wuchsen die Dateien zusammen von 117 auf 132 MB, einzelne auf das Dreieinhalbfache. Blatt packt die Objekte wie das Original zusammen, jetzt sind es 114 MB.

**Zwei Fehler des Versuchs** hat Schritt 21 gefunden: Seine Markierung verdeckte den Text, statt ihn durchscheinen zu lassen, und sieben der 94 neu geschriebenen Dateien waren verschlüsselt und danach nicht mehr. Die Zahlen oben gelten für den Versuch, die heutigen stehen in [pdf-schreiben.md](pdf-schreiben.md#geprüft).

**Nicht geprüft:** Freihand, Acrobat und andere Leser. Notizen hat Schritt 25 geprüft, Formularfelder Schritt 27. Das Speichern auf die Platte und den Austausch in der App hat Schritt 22 geprüft, verschlüsselte Dateien Schritt 28.

## Schritte

Wie bisher bekommt jeder Schritt eine eigene Sitzung und einen eigenen Branch.

| # | Schritt | Umfang | wartet auf |
| --- | --- | --- | --- |
| 21 | PDFs schreiben, erledigt | groß | – |
| 22 | Drehen, rückgängig, speichern, erledigt | groß | 21 |
| 23 | Seiten löschen und verschieben, erledigt | mittel | 22 |
| 24 | Text markieren, erledigt | mittel | 22 |
| 25 | Notizen, erledigt | mittel | 24 |
| 26 | Freihand | mittel | 24 |
| 27 | Formulare ausfüllen, erledigt | groß | 22 |
| 28 | Verschlüsselte Dateien speichern, erledigt | mittel | 21 |
| 29 | Seiten aus einer anderen PDF einfügen | mittel | 23 |
| 30 | Nach einem Absturz wiederherstellen | klein | 22 |
| 31 | Abschluss | mittel | alle |

Die offenen Schritte ändern dieselben Stellen der App und kommen besser nacheinander.

### 21 PDFs schreiben

**Erledigt**, siehe [pdf-schreiben.md](pdf-schreiben.md). `blatt-pdf` bekommt beide Schreibwege, noch ohne Oberfläche. Es liest über hayro-syntax und schreibt nur, was sich geändert hat, in der Form der Querverweise, die die Datei schon benutzt.

Fertig, wenn der Versuch von oben als Test im Repository steht und dieselben Ergebnisse bringt, neu geschriebene Dateien höchstens 10 % größer werden und der Schreibcode zufällig verfälschte Dateien ohne Absturz übersteht. Eine Testdatei gibt weniger Objekte an, als sie enthält; neue Nummern dürfen sich darauf nicht verlassen.

### 22 Drehen, rückgängig, speichern

**Erledigt**, siehe [drehen-speichern.md](drehen-speichern.md). Eine gedrehte Textseite steht nach 4 ms da und ist nach 9 bis 21 ms neu gezeichnet, Strg+S dauert bei 18 MB 18 ms, Start und Bildrate sind unverändert.

Der erste Durchstich vom Klick bis zur Datei, mit der einfachsten Änderung. Dazu gehören Strg+Z, Strg+S, „Speichern unter“, die Frage beim Schließen und der Austausch des Dokuments ohne Flackern. Hier entsteht auch das meiste an Gerüst: `blatt-view` behält die Bilder unveränderter Seiten, und `blatt-dialog` lernt den Speichern-Dialog. Das Original für `blatt-pdf` öffnet die App im Hintergrund und nicht beim Start, denn das kann bis zu 70 ms dauern.

Fertig, wenn eine gedrehte Seite eines Textdokuments nach höchstens 50 ms zu sehen ist, Strg+S bei 18 MB höchstens 0,2 s braucht, Start und Bildrate gleich bleiben und ein Abbruch mitten im Speichern das Original nicht beschädigt.

### 23 Seiten löschen und verschieben

**Erledigt**, siehe [seiten-loeschen.md](seiten-loeschen.md). In keiner der 23 mehrseitigen Testdateien, die sich ändern lassen, steht nach dem Speichern noch Text einer gelöschten Seite.

In den Miniaturen, mit Mehrfachauswahl, Ziehen und Tastatur. Suche, Links, Gliederung und Seitennamen müssen danach stimmen. Zeigt etwas auf eine gelöschte Seite, fällt der Verweis weg. Hier greift Entscheidung 2. Den Inhalt der Seite entfernte `blatt-pdf` schon seit Schritt 21; dazu kamen ihre Formularfelder, ihr Text in der Struktur für Screenreader, Titel von Lesezeichen und Namen von Zielen.

Fertig, wenn der Text einer gelöschten Seite nach dem Speichern nirgends mehr in der Datei steht.

### 24 Text markieren

**Erledigt**, siehe [text-markieren.md](text-markieren.md). Eine Markierung steht im nächsten Bild und ist in Textdokumenten nach 16 bis 29 ms neu gezeichnet. Auch von fremden Markierungen bleibt nach dem Löschen nichts in der Datei.

Textmarker, Unterstreichen und Durchstreichen auf der vorhandenen Textauswahl, in wenigen Farben. Markierungen lassen sich anklicken, umfärben und löschen, auch die aus anderen Programmen. Hat eine davon kein eigenes Bild, zeichnet Blatt sie seit Schritt 25 selbst.

### 25 Notizen

**Erledigt**, siehe [notizen.md](notizen.md). Eine Notiz steht im nächsten Bild und ist in Textdokumenten nach 12 bis 22 ms neu gezeichnet. Notizen und Kommentare aus anderen Programmen lassen sich lesen, auch mit Verbot und ohne „Bearbeiten“, und ändern. Ein alter Text verschwindet aus der Datei, wie gelöschter.

Ein Symbol auf der Seite mit Text dahinter. Vorhandene Notizen und Kommentare zeigt Blatt ebenfalls, auch wenn sie kein eigenes Bild mitbringen; hayro zeichnet solche nicht. Den Verfasser schreibt Blatt nicht in neue Notizen. Soll er später hinein, gehört das zu den Einstellungen, die der Änderungsverlauf ohnehin braucht.

### 26 Freihand

Linien mit Maus und Stift, geglättet, dazu ein Radierer für ganze Striche.

### 27 Formulare ausfüllen

**Erledigt**, siehe [formulare.md](formulare.md). Ein Buchstabe steht nach rund 3 ms da, und alle sieben ausfüllbaren Formulare des Testkorpus kommen durch Ausfüllen, Ändern und Leeren. Alte Werte verschwinden aus der Datei. Die Freischaltung von Adobe entfernt Blatt bei jeder Änderung.

Textfelder, Kästchen, Optionsfelder und Auswahllisten. Blatt zeichnet den Inhalt selbst in die Datei, damit ihn jeder Leser zeigt.

Grenzen, die Blatt dem Nutzer sagt: Es führt kein JavaScript aus, Summen rechnen sich also nicht von allein. Reine XFA-Formulare gehen nicht. Enthält ein Formular beides, wie die US-Steuerformulare im Testkorpus, füllt Blatt den normalen Teil aus und entfernt den XFA-Teil, weil er sonst alte Werte zeigt. Beim Löschen von Seiten entfernt es ihn schon seit Schritt 23.

### 28 Verschlüsselte Dateien speichern

**Erledigt**, siehe [verschluesselt-speichern.md](verschluesselt-speichern.md). Eine geschützte Datei bleibt beim Speichern geschützt, mit denselben Passwörtern und Verboten. Die Verfahren kommen aus RustCrypto, eigener Code sind nur die Regeln von ISO 32000-2. Blatt nimmt immer das Verfahren, das die Datei schon benutzt, RC4 und MD5 also nur in Dateien, die damit verschlüsselt sind.

Fertig, wenn für RC4, AES-128 und AES-256 (Revision 5 und 6), beim Anhängen und beim Neuschreiben, gilt:

- Die gespeicherte Datei öffnet sich in hayro mit beiden Passwörtern, und die Verbote sind dieselben.
- Die Kryptografie von .NET entschlüsselt die neuen Teile richtig. Der PDF-Leser von Windows öffnet die Dateien bis Revision 5; Revision 6 kennt er nicht. Die kommt bei der Handprobe in Schritt 31 dran.
- Kein neuer Text steht lesbar in der Datei, und kein Zufallswert kommt zweimal vor. Beides fiele beim Öffnen nicht auf und braucht deshalb eigene Tests.
- Passt der berechnete Schlüssel nicht zum Prüfwert in der Datei, speichert Blatt nicht.

### 29 Seiten aus einer anderen PDF einfügen

Per Dialog oder durch Ablegen auf den Miniaturen. Mitkopiert wird alles, was die Seiten brauchen, und sonst nichts.

### 30 Nach einem Absturz wiederherstellen

Blatt legt den Anhang ungespeicherter Änderungen im Ordner seiner Einstellungen ab und bietet ihn beim nächsten Öffnen der Datei an. Bei geschützten Dateien ist der Anhang seit Schritt 28 verschlüsselt wie die Datei selbst.

### 31 Abschluss

Code-Bewertung wie nach Schritt 7, alle Messungen noch einmal, „Bereinigt speichern“ als eigener Menüpunkt und eine Handprobe der gespeicherten Dateien in Acrobat, Edge, Firefox und Vorschau auf dem Mac.

## Sonderfälle

| Datei | Verhalten |
| --- | --- |
| verbietet Änderungen | Blatt hält sich daran, getrennt nach Seiten, Anmerkungen und Formularen. Das Eigentümerpasswort hebt es auf, wie beim Drucken |
| digital signiert | Vor dem ersten Speichern sagt Blatt, dass die Signatur danach als verändert gelten kann, und schlägt eine Kopie vor |
| beschädigt | wird beim Speichern neu geschrieben. Blatt sagt das vorher |
| schreibgeschützt oder ohne Rechte im Ordner | Blatt schlägt „Speichern unter“ vor, die Änderungen bleiben |
| inzwischen von einem anderen Programm geändert | Blatt überschreibt nicht, sondern fragt |

## Risiken

- **Speicher:** Solange es Änderungen gibt, liegt die Datei zweimal im Speicher. Gemessen bei 500 MB: 1,1 GB statt 0,6, und für rund 0,1 s nach jeder Änderung 1,6 GB. Zu überlegen ist, ob Blatt vor sehr großen Dateien warnt.
- **Große Scans:** Das Zeichnen einer Seite mit großen Bildern dauert länger als 50 ms, bei der Zeitschrift 135 ms. Beim Drehen und Markieren fällt das nicht auf, weil sich das alte Bild mitdreht und die Markierung sofort darin steht. Für Notizen reicht das auch. In Formularen zeichnet Blatt beim Schreiben nur das eine Feld. Ob es für Freihand genügt, zeigt Schritt 26.
- **US-Steuerformulare in Acrobat:** Sie tragen eine Freischaltung von Adobe, die durch jede Änderung ungültig wird. Blatt entfernt sie seit Schritt 27 bei jeder Änderung, siehe [formulare.md](formulare.md#freischaltung-von-adobe). Ob Acrobat danach wirklich schweigt, zeigt erst die Handprobe in Schritt 31.
- **Schriften in Formularen:** Blatt nimmt die Schrift des Formulars und für fehlende Zeichen die Standardschriften, also westeuropäische Zeichen. Für Kyrillisch oder Chinesisch müsste es eine Schrift einbetten. Das kommt mit den Systemschriften (Schritt 8).

## Nicht in 0.2

Änderungsverlauf (Entscheidung 3), Fließtext ändern, Schwärzen, Unterschreiben, Stempel, Kommentare beantworten und neue Formularfelder anlegen. Vieles davon sieht das Konzept als Erweiterung vor.
