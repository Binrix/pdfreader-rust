# Formulare ausfüllen

Stand: 1. Januar 2027 · Schritt 27 aus dem [Fahrplan](fahrplan.md), geplant in [bearbeiten.md](bearbeiten.md)

Blatt füllt Formulare aus: Textfelder, Kästchen, Optionsfelder und Auswahllisten. Was man einträgt, zeichnet es selbst in die Datei, damit jedes Programm es zeigt.

Kurzfassung: Ein getippter Buchstabe ist nach rund 3 ms zu sehen, in der Regel also im nächsten Bild, und steht dann schon so da wie später in der Datei. Alle sieben ausfüllbaren Formulare des Testkorpus kommen mit ihren 319 Feldern durch Ausfüllen, Ändern und Leeren, ohne dass sich daneben ein Pixel ändert. Der PDF-Leser von Windows zeigt sie genauso. Von einem überschriebenen Wert bleibt nichts in der Datei, und in geschützten Dateien ist nichts Neues ohne Passwort lesbar. Skripte und reine XFA-Formulare gehen nicht, das sagt Blatt. Start, Bildrate und die übrigen Werkzeuge sind so schnell wie vorher. Offen ist, wie Acrobat auf die geänderten US-Steuerformulare reagiert.

## Bedienung

„Bearbeiten“ muss dafür nicht an sein. Die Felder sind leicht blau hinterlegt. Das zeigt nur das Fenster, es steht weder in der Datei noch auf dem Papier.

| Aktion | Eingabe |
| --- | --- |
| Feld ausfüllen | hineinklicken und schreiben |
| Zum nächsten, zum vorigen Feld | Tab, Umschalt+Tab, auch über Seiten hinweg |
| Fertig geschrieben | Enter, in mehrzeiligen Feldern Strg+Enter; Tab; Klick daneben |
| Verwerfen, was man gerade geschrieben hat | Esc |
| Kästchen an- und ausschalten | Klick oder Leertaste |
| Unter Optionsfeldern wählen | Klick oder Pfeiltasten |
| Aufklappliste | Klick, Leertaste oder Alt+Pfeil öffnet sie; Pfeiltasten wählen auch ohne Öffnen, ebenso Anfangsbuchstaben; Entf leert sie |
| Liste | Klick oder Pfeiltasten; wo mehrere erlaubt sind, auch mit Strg, Umschalt und Strg+A |
| Scrollen, ohne das Feld zu verlassen | Bild auf, Bild ab, Mausrad |

- **Ein ganzes Feld ist ein Schritt** für Rückgängig, nicht jeder Buchstabe. Solange man schreibt, wirkt Strg+Z im Feld.
- **Buchstaben sind beim Schreiben nur Buchstaben.** Strg+S speichert mitten im Schreiben, mit dem Text bis dahin, und das Feld bleibt offen.
- **Die Tab-Taste** folgt der Reihenfolge, die das Formular vorgibt (`/Tabs`, sonst die Liste der Seite), und holt das Feld ins Bild. Nach dem letzten geht sie weiter zu den Knöpfen des Fensters.
- **Wer weiterschreibt, nachdem er weggescrollt hat,** landet wieder beim Feld.
- **Was nicht passt, nimmt Blatt nicht an,** und sagt warum: „There is room for 8 characters“, „There is no more room in this field“.
- **Nichts geht verloren:** Ein angefangenes Feld zählt als ungespeicherte Änderung. Es ist dabei, wenn man speichert, druckt, das Fenster schließt oder ein anderes Dokument öffnet.

### Grenzen

Blatt sagt sie dann, wenn sie jemanden betreffen, und nicht bei jedem Öffnen.

| Was | Was Blatt tut |
| --- | --- |
| Skripte, etwa für Summen | führt sie nicht aus. Beim ersten ausgefüllten Feld: „Blatt does not run the scripts of this form, so check its sums yourself“ |
| reine XFA-Formulare | „This form only works in programs of Adobe, and cannot be filled in here“, beim ersten Klick oder Tab |
| Formulare mit beidem | füllt den normalen Teil aus und entfernt den XFA-Teil, sonst zeigte er in Acrobat die alten Werte |
| getippte Zeichen, die keine Schrift des Feldes hat | nimmt es nicht an: „The font of this form cannot show “ж”“. Der übrige Text bleibt stehen |
| solche Zeichen, die schon in der Datei stehen | behält es im Wert und zeigt an ihrer Stelle ein leeres Kästchen: „The font of this form cannot show “Ł”, “ź”, so boxes take their place“ |
| Text, der schon in der Datei zu lang für sein Feld ist | lässt sich kürzen, auch Zeichen für Zeichen. Neues kommt erst hinein, wenn Platz ist |
| Texte über 20.000 Zeichen | lassen sich nicht ändern, sonst ginge der Rest verloren: „This field is locked and cannot be changed“ |
| Passwörter | sind als Sternchen zu sehen und kommen nie in die Datei: „Passwords are not saved with the document“ |
| Unterschriftsfelder | „Blatt cannot sign documents“ |
| Knöpfe | tun nichts: „The buttons of this form do nothing in Blatt“ |
| gesperrte Felder | „This field is locked and cannot be changed“ |

### Verbote

Der PDF-Standard erlaubt das Ausfüllen mit dem Recht für Anmerkungen (Bit 6) oder mit einem eigenen (Bit 9, ab Revision 3 der Verschlüsselung). Eines davon genügt.

| Die Datei erlaubt | Was geht |
| --- | --- |
| nur das Ausfüllen | ausfüllen und speichern. „Bearbeiten“ bleibt aus |
| nur Seiten zu ändern | nur das. Ein Klick in ein Feld sagt: „The author of this document does not allow filling in its form“ |

Das Eigentümerpasswort hebt alles auf. Unverändert bleiben schreibgeschützte und verborgene Felder, solche mit gesperrtem Inhalt (`LockedContents`) und solche, die eine Unterschrift gesperrt hat (`/FieldMDP`).

### Unterschriebene Dateien

Vor dem ersten Speichern schlägt Blatt wie bisher eine Kopie vor, weil die Unterschrift danach als verändert gelten kann. Es gibt eine Ausnahme: Hat der Verfasser die Datei zertifiziert und das Ausfüllen erlaubt (`/DocMDP`, Stufe 2 oder 3), und sind nur leere Felder ausgefüllt, fragt Blatt nicht. Solche Werte hängt es an, und der unterschriebene Teil bleibt Byte für Byte stehen.

## Wie Felder aussehen

- **Rahmen, Hintergrund und Farben** kommen aus der Datei (`/MK`, `/BS`, `/DA`), mit allen fünf Arten von Rahmen. Auch gedrehte Felder, gedrehte Seiten und verschobene Ränder stimmen.
- **Die Schrift** ist die des Formulars, wenn sie das Zeichen hat. Fehlt es, nimmt Blatt für dieses eine Zeichen die passende Standardschrift (Helvetica, Times oder Courier). Beides geht im selben Wort.
- **Namen wie „Łódź“** schreibt Acrobat mit einer eigenen Schrift, die nur im Bild des Feldes steht. Blatt benutzt sie weiter, wenn der Text solche Zeichen enthält. Erst wenn auch sie ein Zeichen nicht hat oder nicht sagt, wofür ihre Zeichen stehen, kommt ein Kästchen. Der Wert in der Datei ist in jedem Fall vollständig.
- **Ohne feste Schriftgröße** rechnet Blatt sie aus: Eine Zeile füllt die Höhe des Feldes, mehrzeiliger Text ist höchstens 12 Punkt groß. Ist der Text zu lang, schrumpft er, bis 4 Punkt.
- **Ein Kasten je Zeichen:** Stehen in der Datei mehr Zeichen als Kästen, rücken sie zusammen, damit keines fehlt.
- **Kästchen und Optionsfelder** behalten das Bild aus der Datei. Fehlt es, zeichnet Blatt das Zeichen, das die Datei nennt: Häkchen, Kreuz, Punkt, Raute, Stern oder Quadrat.

### Felder ohne Bild

Manche Programme schreiben nur den Wert in die Datei und verlassen sich darauf, dass der Leser ihn zeichnet (`/NeedAppearances`). Blatt zeichnet solche Felder gleich nach dem Öffnen selbst.

- **Das ist keine Änderung.** Kein Punkt vor dem Namen, keine Frage beim Schließen, und eine Kopie ohne weitere Änderung bleibt Byte für Byte die alte.
- **Sobald jemand etwas ausfüllt,** schreibt Blatt alle fehlenden Bilder mit und nimmt das Kennzeichen heraus. Dann zeigt die Felder auch ein Programm, das selbst keine zeichnet.
- **Kann Blatt ein Zeichen nicht zeigen,** bleibt das Kennzeichen stehen, damit ein Programm mit mehr Schriften das Feld richtig zeichnet. Ein vorhandenes Bild mit Text ersetzt Blatt dann nur, wenn jemand dieses Feld ändert.

## So funktioniert es

```
Datei ─→ Felder lesen ─→ Feld anklicken ─→ schreiben ─→ fertig ─→ Command ─→ blatt-pdf ─→ hayro ─→ Seite
                                              └─→ nur dieses Feld zeichnen ─→ über die Seite legen
```

### Felder lesen

Der Thread, der auch Anmerkungen und Gliederung liest, liest das Formular, sobald die erste Seite scharf ist. Der Start wartet also nicht darauf. Was ein Feld nicht selbst sagt, erbt es von den Knoten darüber: Art, Schrift, Wert, Länge. Felder, die nur auf einer Seite stehen und im Formular fehlen, findet Blatt auch. Kreise im Baum enden von selbst.

### Während man schreibt

Die Seite nach jedem Buchstaben neu zu zeichnen, wäre bei großen Seiten zu langsam. Blatt zeichnet deshalb nur das eine Feld:

- **`Sheet`** baut eine winzige PDF mit einer Seite derselben Größe und nur diesem Feld darauf. hayro zeichnet davon den Ausschnitt des Feldes, auf einem eigenen Thread.
- **Dasselbe Bild** kommt später in die Datei. Was man beim Schreiben sieht, steht also auch danach an derselben Stelle, und beim Verlassen des Feldes springt nichts.
- **Schreibmarke und Auswahl** rechnet `Layout` aus denselben Breiten, mit denen auch der Text gesetzt wird. Tastatur, Zwischenablage und Eingabehilfen übernimmt ein unsichtbares Textfeld von Slint.
- **Nach dem Verlassen** liegt das Bild des Feldes in den alten Kacheln, bis die Seite neu gezeichnet ist.

### In der Datei

| Art | Was Blatt schreibt |
| --- | --- |
| Text | `/V` in ASCII oder UTF-16, Zeilen enden mit CR; dazu das Bild |
| Kästchen, Optionsfelder | den Namen des Zustands aus dem Bild (`/AP /N`), in `/V` und für jede Stelle in `/AS` |
| Listen | den Wert aus `/Opt`, nicht die Beschriftung; dazu `/I` und `/TI`, den Anfang der Ansicht |

- **Steht ein Feld an mehreren Stellen,** zeigen alle dasselbe.
- **Die Art des Feldes** (`/FT`) steht danach bei ihm selbst, auch wenn es sie geerbt hat. Der PDF-Leser von Windows zeigt es sonst nicht, wenn sie zwei Ebenen darüber steht.
- **Kein Name, kein Datum.** Das Änderungsdatum eines ausgefüllten Feldes entfernt Blatt.

### Alte Werte

Überschriebenes muss verschwinden, wie gelöschter Text. Hatte ein Feld beim Öffnen schon einen Wert oder gibt es einen XFA-Teil, schreibt Blatt die Datei beim Speichern neu. Sonst hängt es an. Als Wert zählt alles, was in `/V`, `/RV` oder `/I` steht, auch wenn Blatt es nicht versteht, etwa eine Auswahl, die es in der Liste gar nicht gibt.

| Stelle | Warum |
| --- | --- |
| `/V`, auch ein geerbter darüber | der Wert. Andere Felder, die ihn geerbt haben, bekommen ihn selbst |
| `/RV` | derselbe Text mit Formatierung |
| alle Bilder des Feldes | sie zeigen den alten Text, auch die für Maus und Tastendruck |
| Einträge, die der Standard nicht kennt | nur, wenn sie den alten Wert wiederholen, auch in Listen und Verzeichnissen. Programme legen dort eigene Kopien ab |
| XFA-Teil | er enthält alle Werte noch einmal |
| Beschreibung des Feldes (`/Contents`) und Texte in der Struktur für Screenreader | nur, wenn sie den alten Wert wiederholen |
| ältere Fassungen der Datei | sie fallen beim Neuschreiben weg |

**Der Vorgabewert (`/DV`) bleibt.** Ihn hat der Verfasser des Formulars festgelegt, und „Zurücksetzen“ in anderen Programmen braucht ihn. Nur wenn er genau dem überschriebenen Wert entspricht, geht er mit, denn dann ließe sich der alte daran ablesen.

**Bei Auswahllisten** hat jede Auswahl zwei Namen, den Wert in der Datei und die Beschriftung. Blatt sucht nach beiden, bei mehreren nach jeder einzelnen. Die Liste der Auswahlen selbst bleibt natürlich stehen.

**Bei Kästchen und Optionsfeldern** sucht Blatt nur in Einträgen, die der Standard nicht kennt. Beschreibung und Struktur nennen dort die Knöpfe selbst und sagen nicht, welcher gedrückt war, und der Vorgabewert ist einer von wenigen Zuständen.

### Freischaltung von Adobe

Die US-Steuerformulare im Korpus tragen ein Siegel von Adobe (`/Perms /UR3`), das im kostenlosen Reader früher zusätzliche Funktionen freigeschaltet hat. Es ist eine Unterschrift über die ganze Datei, und jede Änderung durch ein anderes Programm macht sie ungültig. Der Reader meldet dann, dass die erweiterten Funktionen nicht mehr verfügbar sind, und kann das Ausfüllen verweigern.

Blatt entfernt das Siegel deshalb bei jeder Änderung, auch beim Drehen oder Löschen von Seiten. Danach ist die Datei ein gewöhnliches Formular. Eine echte Unterschrift ist das Siegel nicht, deshalb fragt Blatt dafür auch nicht nach einer Kopie.

Quellen: die [Erklärung von iText](https://kb.itextpdf.com/itext/why-do-i-get-an-error-saying-that-use-of-extended-) zu genau dieser Meldung, die [Beschreibung von Foxit](https://developers.foxit.com/developer-hub/document/adobe-reader-extensions-usage-rights) und der Abschnitt über `/UR3` im PDF-Standard. **Mit Acrobat selbst ist das nicht geprüft,** weil hier keines installiert ist. Das gehört zur Handprobe in Schritt 31.

## Aufbau

| Ort | Aufgabe |
| --- | --- |
| `blatt-pdf` | `form` liest und schreibt Formulare, in Modulen für Baum, Aussehen, Schriften, Satz, Zeichnen, Schreiben und das einzelne Feld; `Changes::fields` nimmt die neuen Werte; `signed` kennt `/DocMDP`, `/FieldMDP` und das Siegel |
| `blatt-doc` | `Fields`, die Werte seit dem Öffnen, und `FillField`, ein Schritt für Rückgängig |
| `blatt-text` | `Permissions::fill` |
| `blatt-render-hayro` | `draw_part` zeichnet einen Ausschnitt einer Seite auf durchsichtigem Grund |
| `blatt-testkit` | `form`: Dateien mit Formularen; drei verschlüsselte aus `tools/make-locked-pdfs.ps1` |

| Modul in `blatt-app` | Aufgabe | Slint-Typen |
| --- | --- | --- |
| `app/fill` | Felder betreten, schreiben, wählen, verlassen | ja |
| `fields` | was ein Feld annimmt, Wörter und Zeilen im Text, Reihenfolge | nein |
| `field_pictures` | der Thread, der das Feld zeichnet | nein |
| `ui/form.slint` | Felder, Schreibmarke, aufgeklappte Liste, Angaben für Screenreader | – |

Neue Pakete gibt es nicht. `blatt-pdf` benutzt jetzt `hayro-font` direkt, das über hayro schon dabei war: Es sagt, welche Zeichen eine Schrift hat und wie breit sie sind, und zwar genau so, wie hayro sie danach zeichnet.

**Für spätere Schritte:**

- **Formulare auf eingefügten Seiten** (Schritt 29): Ihre Felder müssen in den Baum des Formulars. `form/write` legt ihn schon an, wenn ein Feld darin fehlt (`loose`).
- **Wiederherstellen** (Schritt 30): Der Anhang enthält auch ausgefüllte Felder. Passwörter stehen während der Sitzung als Sternchen darin, nie im Klartext.
- **Andere Schriften** (Schritt 8): `face` braucht dann eine eingebettete Schrift als weitere `Source`.

## Messwerte

Rechner und Verfahren wie in [drehen-speichern.md](drehen-speichern.md#messwerte), Release-Build mit LTO.

### Ausfüllen

Mit dem US-Steuerformular 1040 (`irs-f1040-2023`, 139 Felder) bei 113 %, Median (längste) aus drei Läufen mit je 12 Textfeldern zu 6 Buchstaben und 9 Kästchen:

| Was | im nächsten Bild | neue Bytes sind da | Seite neu gezeichnet |
| --- | ---: | ---: | ---: |
| ein Buchstabe | 3,1 ms (4,6) | – | – |
| Textfeld verlassen | 2,0 ms (3,5) | 0,8 ms | 13,7 ms (21,3) |
| Kästchen umschalten | 0,8 ms (1,2) | 1,1 ms | 13,4 ms (20,1) |
| rückgängig | 0,7 ms (1,5) | 1,2 ms | 13,4 ms (17,3) |

- **Ein Bild** dauert bei 240 Hz 4,2 ms. Ein Buchstabe steht also in der Regel im nächsten, selten erst im übernächsten.
- **Nichts flackert:** Weiße Flächen gab es in keinem Bild, und beim Schreiben fiel keines aus (242 bis 247 Bilder/s).
- **Speichern** dauert 12 bis 18 ms. Die Datei wird dabei jedes Mal neu geschrieben, weil das Formular einen XFA-Teil hat.
- **Der W-4** (`irs-fw4-2023`) ist gleich schnell: 2,9 ms (5,2) je Buchstabe, 12,4 ms (14,2) bis zur neu gezeichneten Seite.
- **Das Formular zu lesen** dauert im Hintergrund 4 ms bei 139 Feldern, 7 ms bei den 142 Seiten von `irs-p17-2023`, die kein Formular haben, und 0,3 ms beim Haushaltsanhang mit 1.298 Seiten.

### Vorher und nachher

„Vorher“ ist `main` (f688ec2), beide Programme liefen abwechselnd.

Start: `--startup`, je 40 Läufe, abwechselnd zuerst die eine und die andere Fassung, Median (Spanne ohne die äußeren 5 %).

| | Vorher | Nachher | Unterschied der Paare |
| --- | --- | --- | ---: |
| `irs-f1040-2023`, 139 Felder | 161 ms (157–167) | 162 ms (155–165) | −0,5 ± 0,6 ms |
| eigene Datei, deren Felder kein Bild haben | 160 ms (155–166) | 159 ms (153–167) | 0,1 ± 0,9 ms |
| `irs-p17-2023`, ohne Formular | 161 ms (157–168) | 162 ms (158–168) | 1,4 ± 0,8 ms |
| Haushaltsanhang, 1.298 Seiten | 162 ms (154–168) | 161 ms (155–167) | 0,6 ± 0,7 ms |

Der private Speicher ist gleich: 109, 88, 123 und 129 MB.

Bildrate und Textauswahl mit `irs-p17-2023`: `--bench` und `--bench-select`, Median aus 3 Läufen. „Arbeit“ ist die mittlere Rechenzeit des UI-Threads je Bild.

| | Bilder/s vorher | nachher | Arbeit vorher | nachher |
| --- | ---: | ---: | ---: | ---: |
| Scrollen, 1,5 px/pt | 238 | 238 | 0,19 ms | 0,19 ms |
| Zoomstufen | 234 | 234 | 0,20 ms | 0,20 ms |
| Scrollen, 2,93 px/pt | 237 | 238 | 0,21 ms | 0,20 ms |
| Schnelles Scrollen | 242 | 243 | 0,21 ms | 0,20 ms |
| Schnelle Zoomfolge | 235 | 234 | 0,20 ms | 0,20 ms |
| Text auswählen bei 113 % | 233 | 233 | 0,26 ms | 0,27 ms |
| Text auswählen bei 25 % | 233 | 232 | 0,25 ms | 0,26 ms |
| Scrollen, alles ausgewählt | 238 | 238 | 0,18 ms | 0,20 ms |

Drehen, Markieren und Notizen mit `irs-p17-2023`: `--bench-edit`, `--bench-mark` und `--bench-note`, Median aus 3 Läufen.

| | vorher | nachher |
| --- | ---: | ---: |
| Seite drehen, im nächsten Bild | 2,5 ms | 2,6 ms |
| Seite drehen, neu gezeichnet | 13,3 ms | 13,3 ms |
| Seite löschen | 2,0 ms | 2,4 ms |
| Seite verschieben | 1,0 ms | 1,0 ms |
| Alle Seiten drehen, neu gezeichnet | 16,3 ms | 16,7 ms |
| Textmarker, im nächsten Bild | 5,7 ms | 5,5 ms |
| Textmarker, neu gezeichnet | 18,2 ms | 18,4 ms |
| Unterstreichen, im nächsten Bild | 2,8 ms | 2,9 ms |
| Alle 142 Seiten markieren | 15,5 ms | 13,2 ms |
| Neue Notiz, im nächsten Bild | 2,1 ms | 2,2 ms |
| Neue Notiz, neu gezeichnet | 16,0 ms | 15,9 ms |
| Anderer Text in einer Notiz, neu gezeichnet | 16,0 ms | 16,3 ms |

**Das Programm** ist 27,9 statt 26,9 MB groß.

## Geprüft

- **Testkorpus:** Das Werkzeug `forms` füllt jedes Feld jeder Datei aus, speichert, öffnet das Ergebnis neu, trägt andere Werte ein, speichert und öffnet wieder, und leert. Nach jedem Schritt vergleicht es alle Werte, das Bild im Feld mit dem, das beim Schreiben zu sehen wäre, und jedes Pixel daneben. Elf Dateien haben ein Formular, sieben davon lassen sich ausfüllen, mit zusammen 319 Feldern. Alle stimmen, und neben den Feldern ändert sich kein Pixel. Alte Werte sind auch in entpackten Datenblöcken nicht mehr zu finden. Eine Gegenprobe, die ein Feld absichtlich falsch ausfüllt, fällt in allen sieben auf.
- **Eigene Dateien:** zehn Formulare mit dem, was im Korpus fehlt: Optionsfelder; geerbte Angaben über mehrere Ebenen; Felder an mehreren Stellen und solche, die im Formular fehlen; fehlende Bilder mit `/NeedAppearances`; alle Rahmen; Seiten mit `/Rotate` 0, 90, 180 und 270, verschobenem Rand und gedrehten Feldern; drei Verschlüsselungen. Alle 50 Felder stimmen nach jedem Schritt. Was darin nicht vorkommt, etwa Optionsfelder, die gemeinsam schalten, prüfen eigene Tests.
- **Mit dem PDF-Leser von Windows:** In allen sieben Korpusformularen und neun eigenen Dateien steht jeder Text im richtigen Feld, höchstens 2 Punkt neben der Stelle, an der Blatt ihn zeigt. So viel macht die andere Ersatzschrift von Windows aus. Neben den Feldern gleicht jedes Pixel dem Original. Die zehnte Datei ist mit AES-256 verschlüsselt, das kennt er nicht. Bei einer Datei meldet das Skript eine Abweichung, weil sich darin zwei Felder überlappen.
- **Geschützte Dateien:** .NET entschlüsselt neun Fassungen mit RC4, AES-128 und AES-256 und findet genau die neuen Werte. Ohne Passwort steht kein Wert lesbar darin, auch nicht im Bild des Feldes.
- **Alte Werte:** Eine eigene Datei hat denselben Text in `/V`, `/RV`, `/DV`, im Bild, in privaten Einträgen, in der Beschreibung, in der Struktur für Screenreader und im XFA-Teil. Nach dem Überschreiben steht er nirgends mehr, auch nicht, wenn andere Felder den Wert geerbt haben. Bei Auswahllisten gilt das für Wert und Beschriftung, auch bei mehreren, und für Werte, die Blatt nicht versteht. Auch von einem Häkchen bleibt nichts.
- **Was nicht ins Feld passt:** Felder mit „Łódź“, für das nur das Bild oder gar keine Schrift die Zeichen hat, und mit acht Zeichen, wo vier hineindürfen. Schreiben, kürzen, speichern und schließen ohne Pause dazwischen verliert nichts, auch nicht in anderen Feldern. 5.000 zufällige Eingaben in solchen Feldern ergeben immer etwas, das sich schreiben lässt. Im Fenster ist derselbe Ablauf mit einer Datei geprüft, deren Bild eine eingebettete Schrift hat; danach alles rückgängig gemacht und gespeichert, ist sie Byte für Byte die alte.
- **Verfälschte Dateien:** 16.000 Fassungen von Formularen in den Tests, dazu 4.000 aus dem Testkorpus und 5.000 der eigenen Dateien. Blatt liest, füllt aus, zeichnet und schreibt; nichts stürzt ab, und die langsamste brauchte 1,1 s.
- **Jedes Bild:** Der Pixeltest klickt jetzt auch in Felder, schreibt, schaltet Kästchen um und macht das rückgängig, während er scrollt, zoomt und dreht, und jede Seite hat zwei Felder. In den drei Durchläufen waren 0 von 67.950 Bildern falsch; in 998 davon war gerade ein Feld offen. Ausgenommen sind Schreibmarke, Auswahl und der Rahmen um das Feld. Gefunden hat er, dass dessen runde Ecken vier Pixel des Feldes verdeckten; das ist behoben.
- **Im Fenster, über Fensternachrichten und mit Kopien:** das Steuerformular 1040 mit Maus und Tab ausgefüllt, mit Umlauten und einzelnen Kästen je Ziffer; Kästchen, Optionsfelder, Aufklappliste und Liste mit Mehrfachauswahl; Passwortfeld; gesperrtes Feld; Esc, Strg+Z im Feld und danach; zoomen und weit wegscrollen mitten im Schreiben, dann weitertippen; auf einer gedrehten Seite schreiben; speichern mitten im Schreiben und neu öffnen; Fenster schließen mit angefangenem Feld, abbrechen und dann speichern; geschützte Datei mit Passwort; beide Verbote; reine XFA-Datei; Felder ohne Bild.
- **Nichts geht unterwegs verloren:** Tests bedienen die ganze App ohne Bildschirm (`app/headless`). Sie schließen das Fenster, öffnen ein anderes Dokument, speichern und drucken, während jemand schreibt, auch während gerade gespeichert oder geladen wird.
- **Drucken:** Das ausgefüllte 1040 ist mit „Microsoft Print to PDF“ in eine Datei gedruckt, Text und Häkchen sitzen richtig. Ein Test druckt ein nicht gespeichertes Dokument mit einem ausgefüllten Feld und einem ohne Bild auf einen gedachten Drucker und findet beide. Von der Hinterlegung der Felder kommt nichts aufs Papier.
- **Dateigleichheit:** Alle anderen Änderungen (drehen, umsortieren, markieren, Notizen) ergeben im Testkorpus dieselben Bytes wie vor diesem Schritt. Ausgenommen sind vier Dateien, aus denen jetzt das Siegel von Adobe verschwindet, und die verschlüsselten, in denen jedes Mal neuer Zufall steckt. Die Prüfungen der früheren Schritte (`check`, `delete`, `marks`, `notes`) bestehen weiter, auch mit Windows und .NET.

Selbst prüfen:

```powershell
cargo run --release -p blatt-pdf --example corpus -- forms --out C:\temp\filled corpus
```

```powershell
powershell -ExecutionPolicy Bypass -File tools\check-with-windows.ps1 -Changed C:\temp\filled -Corpus corpus -Forms
```

```powershell
cargo run --release -p blatt-app --features bench -- --bench-form formular.pdf
```

Das letzte schreibt Kopien in den Ordner für temporäre Dateien (`blatt-bench-….pdf`). Die geöffnete Datei bleibt, wie sie ist.

## Bekannte Lücken

**Nicht geprüft**

- **Acrobat, Edge, Firefox und Vorschau.** Ob Acrobat die US-Steuerformulare ohne Siegel klaglos öffnet, ist die wichtigste offene Frage. Alles davon kommt in Schritt 31 dran.
- **Echte Formulare mit Optionsfeldern, zertifizierte und gesperrte Dateien,** und solche, in denen Acrobat Namen wie „Łódź“ geschrieben hat. Im Testkorpus gibt es sie nicht, sie sind nach dem Standard nachgebaut.
- **Linux und macOS:** nicht übersetzt und nicht ausprobiert. Eigenen Code je System gibt es in diesem Schritt nicht.
- **Ein echter Screenreader.** Jedes Feld nennt Name (`/TU`, sonst `/T`), Art und Wert, bei Passwörtern nicht.
- **Eingabehilfen** für Chinesisch oder Japanisch, Touch und Stift, und Bildschirme mit anderer Skalierung.
- **Drucken durch den Dialog** mit ausgefüllten Feldern.

**Fehlt**

- **Summen und Prüfungen** von Eingaben. Dafür bräuchte Blatt JavaScript.
- **Kyrillisch, Griechisch, Chinesisch** und alles andere außerhalb der westeuropäischen Zeichen, wenn das Formular keine Schrift dafür mitbringt. Vorhandene Zeichen bleiben im Wert, zu sehen sind Kästchen.
- **Die Schrift aus dem alten Bild verrät Buchstaben:** Sie enthält oft nur die Zeichen des alten Textes. Braucht der neue Text noch eines davon, das sonst keine Schrift hat, bleibt sie in der Datei, und man sieht ihr an, welche Buchstaben im alten vorkamen, je nach Programm auch, in welcher Reihenfolge sie zuerst kamen. Mit dem letzten solchen Zeichen verschwindet sie.
- **Kopien unlesbarer Werte:** Steht in `/V` etwas, das gar kein Text ist, entfernt Blatt es, weiß aber nicht, wie eine Kopie davon in einem privaten Eintrag aussähe.
- **Suche und Textauswahl** erreichen den Inhalt von Feldern nicht, wie schon vorher. Kopieren geht im Feld selbst.
- **Felder auf gescannten Seiten ohne eigenen Rahmen** sieht man nur an der Hinterlegung.
- **Ein Formular leeren** geht nur Feld für Feld oder mit Strg+Z.
