# Slint-Lizenz: Prüfung und Empfehlung

Stand 21.12.2026 · geprüft gegen die Originaltexte für Slint **1.19.1** (die Version in `crates/blatt-app/Cargo.toml`) · **Keine Rechtsberatung**, siehe [Hinweis am Ende](#hinweis-keine-rechtsberatung)

## Ergebnis in Kürze

- **Es gibt kein ernstes Hindernis.** Slint lässt sich für Blatt unter der gebührenfreien *Royalty-free License 2.0* nutzen, und der Quelltext von Blatt bleibt dabei vollständig unter MIT OR Apache-2.0.
- **Pflicht ist ein Hinweis**: entweder das `AboutSlint`-Widget im Über-Dialog (erreichbar aus dem obersten Menü) oder das „Made with Slint“-Logo auf einer öffentlichen Webseite. Eines von beiden genügt.
- **Zwei Grenzen sind für Blatt relevant:** Die Lizenz gilt nicht für Embedded-Geräte, und sie verbietet, Slints API nach außen weiterzureichen. Der zweite Punkt schränkt den Entwurf der Plugin-Schnittstelle ein (Frage 5).
- **Dritte entscheiden selbst.** Wer Blatt forkt oder das Binary weitergibt, wählt für Slint selbst eine der drei Lizenzen. Die Wahl des Blatt-Projekts bindet niemanden.
- **Empfehlung: bei Slint bleiben**, die Royalty-free License wählen, `AboutSlint` einbauen, und Slint auf die Crate `blatt-app` begrenzen. Details unter [Empfehlung](#empfehlung).

## Quellen

Alle Quellen am **21.12.2026** abgerufen. Das Repository `slint-ui/slint` stand auf `master` bei Commit `e2d79cf`, das Release `v1.19.1` (veröffentlicht am 24.11.2026) bei `5d235f5`.

| Quelle | URL | Lizenzversion |
|---|---|---|
| Lizenzübersicht des Repositorys | <https://github.com/slint-ui/slint/blob/master/LICENSE.md> | verweist auf Royalty-free 2.0, GPLv3, Software License 4.0 (im Tag `v1.19.1`: 3.0) |
| Royalty-free License | <https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Royalty-free-2.0.md> | **Version 2.0**; Wortlaut in `master` und `v1.19.1` identisch (per `diff` geprüft), zuletzt geändert 2025-02-28 (nur ein Link) |
| dieselbe Lizenz auf der Website | <https://slint.dev/legal/royalty-free/> | Version 2.0; Schlüsselstellen stimmen mit dem Repository überein |
| Kommerzielle Lizenz | <https://github.com/slint-ui/slint/blob/master/LICENSES/LicenseRef-Slint-Software-4.0.md>, <https://slint.dev/legal/license/> | Software License **4.0** (seit 12.12.2026 auf `master`; die Version 1.19.1 verweist noch auf 3.0) |
| Lizenz-FAQ | <https://github.com/slint-ui/slint/blob/master/FAQ.md#licensing> | gilt für die oben genannten Lizenzen |
| Beitragsregeln | <https://github.com/slint-ui/slint/blob/master/CONTRIBUTING.md> | Beiträge unter MIT-0 |
| Preise und Pläne | <https://slint.dev/pricing> | Pläne GPLv3, Individual, Royalty-free, Micro/Small/Enterprise |
| Übersicht aller Rechtstexte | <https://slint.dev/legal/> | |
| Markenrichtlinien | <https://slint.dev/brand-guidelines> | Logo unter CC BY-ND 4.0 |
| `AboutSlint` | <https://docs.slint.dev/latest/docs/slint/reference/std-widgets/misc/aboutslint/> | |
| Lizenzangabe der Crate | <https://crates.io/crates/slint/1.19.1> | SPDX: `GPL-3.0-only OR LicenseRef-Slint-Royalty-free-2.0 OR LicenseRef-Slint-Software-3.0` |

**Nicht geprüft:** der vollständige GPLv3-Text (Standardtext; die Aussagen zur GPL stützen sich auf Slints FAQ), die FSF-GPL-FAQ, die „General Terms and Conditions“ von SixtyFPS (sie gelten nur für die bezahlten Pläne) und die Lizenzen der übrigen Abhängigkeiten von Slint.

**Eine Besonderheit:** Der Tag `v1.19.1` nennt als kommerzielle Lizenz noch die Version 3.0, `master` die 4.0. Für Blatt unerheblich, weil wir die Royalty-free License 2.0 nutzen würden, aber ein Zeichen, dass sich die Lizenztexte 2026 mehrfach geändert haben (Juni: Klarstellungen und MIT-0 statt CLA, September und Dezember: kommerzielle Lizenz).

## Die drei Varianten

Slint steht laut `LICENSE.md` unter allen drei Lizenzen zugleich: „You can use the Slint framework under ***any*** of the following licenses, at your choice“. Die Wahl trifft, wer Slint verwendet und weitergibt.

| | Royalty-free 2.0 | GPLv3 | Kommerziell (Software License 4.0) |
|---|---|---|---|
| Kosten | keine | keine | je nach Plan |
| Für | proprietäre **und** quelloffene Desktop-, Mobil- und Web-Anwendungen | quelloffene Software unter GPL-kompatiblen Bedingungen, auch Embedded | proprietäre Anwendungen, auch Embedded |
| Embedded | **ausgeschlossen** | erlaubt | erlaubt |
| Pflicht | Hinweis auf Slint (`AboutSlint` oder Logo auf Webseite) | das fertige Gesamtwerk steht unter GPLv3, Quelltext anbieten | je nach Plan, kein Hinweis nötig |
| Slint-API nach außen | **verboten** | GPL-Regeln | **verboten** |

Daneben nennt die Preisseite einen Plan **„Individual“** (eine Person, eigene Projekte, 0 $, ohne Hinweispflicht, 100 Geräte pro Jahr). Dessen Bedingungen liegen nicht im Repository, und er ist an ein Slint-Konto gebunden. Für ein offenes Projekt, das andere weitergeben und forken, taugt er nicht; ich verfolge ihn nicht weiter.

## Fragen und Antworten

### 1. Kann der Kern unter MIT OR Apache-2.0 bleiben? Was gilt für Quelltext und Binary?

**Ja.** Slints FAQ sagt es ausdrücklich: „whichever Slint license you use, your own source files can stay under a permissive license such as MIT or Apache-2.0“.

- **Quelltext:** Slint liegt nicht im Blatt-Repository, sondern kommt als Cargo-Abhängigkeit. Der Quelltext von Blatt (`.rs`- wie `.slint`-Dateien) bleibt unverändert MIT OR Apache-2.0. Die Royalty-free License enthält keine Copyleft-Klausel und verlangt nichts über die Lizenz der Anwendung.
- **Binary:** Das ausgelieferte Programm enthält Blatt-Code (MIT/Apache) und Slint-Code (Royalty-free). Es gelten die Bedingungen von Slint (Frage 2 und 3) und, wie bei jeder Abhängigkeit, die Hinweispflichten der übrigen Lizenzen (Copyright-Vermerke von MIT und Apache). Dafür braucht es eine Liste der Fremdlizenzen im Programm, etwa mit `cargo-about`; das gilt unabhängig von Slint.
- **Nur bei der GPL-Variante** ändert sich das Bild: „While your software modules can remain under the MIT-license, the work as a whole must be licensed under the GPL.“ Das Binary wäre dann insgesamt GPLv3, der Quelltext von Blatt bliebe trotzdem MIT/Apache.

### 2. Welche Hinweispflichten bestehen?

Die Lizenz (Abschnitt 2) verlangt eines von beidem („do either of the following“):

- **(a) `AboutSlint` in der App:** Das Widget in einem „About“-Bildschirm oder -Dialog anzeigen, der „accessible from the top level menu“ ist. Gibt es keinen solchen Dialog, gehört das Widget auf den Startbildschirm („Splash Screen“). Das Widget kommt aus `std-widgets.slint` und zeigt das „Made with Slint“-Logo.
- **(b) Logo auf einer Webseite:** Das Logo „Made with Slint“ auf einer **öffentlichen** Webseite zeigen, „preferably where the binaries of your Application can be downloaded from“, so, dass jeder Besucher es leicht findet.

Weitere Punkte:

- Die Lizenzhinweise im **Quelltext von Slint** dürfen nicht entfernt oder verändert werden (Abschnitt 3). Bei einer normalen Cargo-Abhängigkeit ohne eigene Patches ist das erfüllt.
- Das Logo steht unter **CC BY-ND 4.0**: unverändert verwenden, keine Farb- oder Seitenverhältnisänderung (Markenrichtlinien). Die Dateien liegen unter `logo/MadeWithSlint-*` im Repository (hell, dunkel, weißer Hintergrund; PNG und SVG).
- Wie das Widget für Screenreader aussieht, habe ich **nicht geprüft**. Da Barrierefreiheit im Konzept Pflicht ist, sollte der Über-Dialog zusätzlich einen normalen Textsatz enthalten (siehe unten).
- Die Markenseite spricht noch von der „Community License“. Gemeint ist die heutige Royalty-free License; der Name ist offenbar nur nicht überall nachgezogen.

### 3. Welche Einschränkungen gibt es?

Abschnitt 3 der Royalty-free License:

1. **Slint nicht allein weitergeben.** Slint darf nur „as part of an Application“ verteilt werden, nicht als eigenständige Bibliothek. Dafür verweist die Lizenz auf die GPLv3.
2. **Kein Embedded.** „The License does not permit the use of the Software within Embedded Systems.“ Das sind Computersysteme, die eine feste Aufgabe in einem größeren mechanischen oder elektrischen System erfüllen (Haushaltsgerät, Kassenterminal, Armaturenbrett). Läuft die Anwendung auf dem allgemeinen Rechner oder Telefon des Nutzers als „one application among many“, ist es kein Embedded.
3. **Slints API nicht nach außen reichen.** „The License does not permit the distribution of Application that exposes the APIs, in part or in total, of the Software.“ Was das für Plugins heißt, steht unter Frage 5.
4. **Lizenzhinweise im Slint-Quelltext erhalten** (siehe Frage 2).

Zu den Plattformen: **Desktop, Mobil und Web sind erlaubt**; das deckt Blatt auf Windows, macOS, Linux und, falls je gewünscht, im Browser ab. Ein Blatt-Build für ein **dediziertes Lesegerät** (E-Reader, Kiosk mit nur dieser App) wäre dagegen Embedded und bräuchte die GPL oder die kommerzielle Lizenz.

**Wer muss die Lizenz annehmen?** Der Lizenztext ist an „You“ gerichtet, also an jeden, der Slint nutzt und weitergibt. Eine Unterschrift, Registrierung oder Meldung an SixtyFPS verlangt der Text **nicht**; die FAQ nennt als einzige Pflichten den Hinweis. Offen ist ein Punkt: Die Preisseite führt den Plan „Royalty-free“ über einen Button zu `account.slint.dev/buy?plan=royalty-free`, also in ein Konto-System. Ob eine Registrierung dort für die Nutzung nötig ist oder nur ein optionaler Komfort, geht aus den Texten nicht hervor. Das sollte eine kurze Mail an `info@slint.dev` klären (siehe [Offene Punkte](#offene-punkte)).

**Wie sicher ist die Lizenz auf Dauer?** Die FAQ verweist auf das „Open-Source Pledge“ in `CONTRIBUTING.md`: Slint wird weiter unter einer OSD-konformen Lizenz entwickelt, und „we commit to provide a royalty-free license“ für Desktop, Mobil und Web. Das ist eine Selbstverpflichtung, kein Vertrag. Die Lizenz für eine bereits veröffentlichte Version wie 1.19.1 hat nach meiner Lesung keine Befristung und keine Kündigungsklausel; ausdrücklich „unwiderruflich“ steht dort aber auch nicht. Für künftige Versionen kann SixtyFPS die Bedingungen ändern, wie es 2026 mit der kommerziellen Lizenz geschehen ist. Konsequenz: Slint-Version festhalten und bei jedem Update die Lizenztexte erneut ansehen.

### 4. Was gilt für Dritte, die Blatt forken oder weitergeben?

**Die Wahl von Blatt gilt nicht automatisch für sie.** SixtyFPS gewährt die Lizenz jedem „You“, der Slint nutzt und weitergibt. Jeder Weitergebende wählt also selbst eine der drei Lizenzen. Die FAQ beschreibt genau diesen Fall: Wird eine MIT-Anwendung geforkt und weiterverteilt, „the person forking the application can choose to use Slint under any one of the licenses“.

Praktisch heißt das:

- **Nur den Quelltext forken oder bauen:** nichts zu beachten, denn Slint ist nicht im Repository.
- **Das unveränderte Binary weitergeben** (Spiegel, Paketverwaltung): Der Weitergebende verteilt Slint und braucht dafür selbst eine der drei Lizenzen. Wählt er Royalty-free, ist die Hinweispflicht schon durch den Über-Dialog erfüllt, solange er ihn nicht entfernt. (Das ist meine Lesung; die Texte sagen es nicht wörtlich.) Das spricht für Variante (a) in Frage 2: Der Hinweis reist mit dem Binary mit.
- **Einen Fork bauen, der `AboutSlint` entfernt:** Dann braucht er Variante (b), also das Logo auf einer Webseite, oder eine andere Lizenz.
- **Proprietärer Fork:** zulässig, mit Royalty-free (Desktop, Mobil, Web) oder kommerzieller Lizenz. Die FAQ sagt: „Yes, provided the person distributing the proprietary program acquired a Slint proprietary license“, oder er entfernt Slint ganz.
- **Fork als Embedded-Gerät:** nur mit GPLv3 (dann ist das Gesamtwerk GPL) oder kommerzieller Lizenz.
- **Fork, der GPL wählt:** darf das, dann steht dessen Binary insgesamt unter GPLv3. Der MIT/Apache-Quelltext von Blatt erlaubt das.

Das Projekt sollte das in einer kurzen Notiz festhalten (siehe [Was Blatt mitliefern muss](#was-blatt-konkret-anzeigen-und-mitliefern-muss)), damit Forker nicht raten müssen. Slints FAQ empfiehlt für den GPL-Fall ausdrücklich einen solchen Vermerk in der Lizenz des Projekts.

### 5. Was gilt für Plugins?

Plugins laufen als WASM-Komponenten in wasmtime und sehen nur `blatt-api`. Sie enthalten keinen Slint-Code und werden nicht mit Slint gelinkt. Daraus folgt:

- **Slints Lizenz verlangt von Plugins nichts**: kein Hinweis, kein Copyleft, keine Lizenzwahl. Plugin-Autoren können ihre Plugins beliebig lizenzieren, auch proprietär. Bei der Royalty-free License ist das unstrittig, weil sie kein Copyleft hat. Unter der GPL-Variante würde ich es ebenfalls so einschätzen (getrennte Programme über eine schmale, von Blatt definierte Schnittstelle), aber das ist eine Auslegungsfrage, die hier nicht geklärt ist.
- **Die Falle ist Abschnitt 3, Punkt 3:** Blatt darf keine Anwendung verbreiten, die Slints API „in part or in total“ nach außen zugänglich macht. Das betrifft die Gestaltung von `blatt-api` und der WIT-Pakete. Sicher ist, was das Konzept ohnehin vorsieht: feste Erweiterungspunkte (Befehle, Werkzeuge, Panels, Render-Filter, Dateiformate, Ereignisse), Plugins zeichnen nicht frei in die Oberfläche. Die Anwendung setzt diese Punkte intern mit Slint um; Slint bleibt Implementierungsdetail.
- **Nicht zulässig** wäre nach meiner Lesung:
  - Slint-Typen (`slint::Image`, `SharedString`, `Model`, Callbacks) in `blatt-api` oder WIT-Schnittstellen,
  - Plugins, die `.slint`-Quelltext liefern, den Blatt mit `slint-interpreter` lädt,
  - eine Panel-Schnittstelle, die Slints Eigenschafts- und Komponentenmodell eins zu eins nachbaut.
- **Sicher ist:** ein eigenes, kleines Blatt-Vokabular für Panels (etwa Listen, Schaltflächen, Text als WIT-Records), das die App auf Slint-Komponenten abbildet. Es liegt auf der richtigen Seite der Grenze, weil es Blatts API ist und nicht Slints.

Die Grenze zwischen „Blatt hat eine eigene API“ und „Blatt reicht Slints API durch“ ist im Lizenztext nicht ausgeführt. Bevor die WIT-Pakete eingefroren werden und besonders, falls Plugins je eigene Oberflächen liefern sollen, sollte SixtyFPS schriftlich bestätigen, dass der Entwurf zulässig ist. Sollte das Konzept später doch Slints API an Plugins weiterreichen, genügt die Royalty-free License nicht. Die kommerzielle Software License 4.0 enthält dieselbe Klausel; es bliebe die GPLv3 (mit offener Frage nach den Folgen für Plugins) oder eine Sondervereinbarung mit SixtyFPS.

### 6. Was gilt für Beiträge Dritter?

Zwei verschiedene Dinge:

- **Beiträge zu Blatt:** Sie stehen wie der Rest unter MIT OR Apache-2.0. Slint ändert daran nichts, weil Slint nicht Teil des Quelltexts ist. Zwei Regeln für `CONTRIBUTING.md`:
  1. Kein Code aus Slints Repository kopieren, außer aus der Dokumentation und den Beispielen. Diese stehen laut `LICENSE.md` unter MIT: „so you can reuse them in any project, including proprietary ones“. Alles andere im Slint-Repository ist GPL, Royalty-free oder kommerziell und gehört nicht in einen MIT/Apache-Quelltext.
  2. Keinen von Slints Compiler erzeugten Code einchecken; er entsteht beim Bauen.
- **Beiträge zu Slint selbst** (falls ein Blatt-Beitragender Slint ändert): Seit Juni 2026 gilt statt einer CLA eine MIT-0-Erklärung. Das ist keine Rechteübertragung: „you keep full rights to your code“. Das betrifft Blatt nicht direkt, schadet aber nicht zu wissen.

Falls Blatt die GPL-Variante nähme, müssten Beiträge GPLv3-kompatibel sein. MIT und Apache-2.0 sind das (Apache-2.0 mit GPLv3, nicht mit GPLv2), neue Abhängigkeiten dürften aber keine inkompatible Lizenz mitbringen.

### 7. Vergleich mit iced (nur kurz, da kein ernstes Hindernis)

iced steht unter MIT: keine Hinweispflicht, keine Embedded-Grenze, keine API-Klausel. Lizenzrechtlich wäre es die einfachere Wahl. Der GUI-Spike (`docs/spike-gui.md`) hat aber gezeigt, dass iced 0.14 keine Barrierefreiheit (AccessKit) bietet, langsamer startet (0,70 statt 0,43 s) und mehr Speicher braucht (309 statt 241 MB). Barrierefreiheit ist im Konzept Pflicht. Die Lizenzauflagen von Slint sind für Blatt leicht zu erfüllen und rechtfertigen den Wechsel nicht.

## Empfehlung

1. **Slint bleibt die Oberfläche.** Die Lizenz ist kein Grund, davon abzuweichen.
2. **Slint unter der Royalty-free License 2.0 nutzen**, nicht unter der GPLv3. Damit unterliegt das Binary keinem Copyleft, die MIT/Apache-Linie des Projekts bleibt auch für das fertige Programm sauber, und proprietäre Forks bleiben möglich. Wer die GPL will, kann sie selbst wählen.
3. **Hinweis über `AboutSlint` im Über-Dialog** (Variante a), erreichbar aus dem Hauptmenü. Das Logo auf README und Download-Seite (Variante b) ist nicht nötig, aber kostenlos und schadet nicht.
4. **Slint nur in `blatt-app`** (und gegebenenfalls einer eigenen UI-Crate) als Abhängigkeit zulassen. `blatt-api`, `blatt-view` und alle Kern-Crates bleiben frei davon. Das hält die API-Klausel (Frage 5) beherrschbar, erleichtert einen späteren Toolkit-Wechsel und lässt den Kern auch in anderen Programmen nutzen. Einrichten lässt sich die Regel mit `cargo-deny` (`bans`) oder einem CI-Test über `cargo tree`.
5. **`blatt-api` ohne Slint-Typen entwerfen** und Panels als eigenes Blatt-Vokabular beschreiben. Vor dem Einfrieren der WIT-Pakete bei SixtyFPS nachfragen.
6. **Slint-Version festhalten** (`Cargo.lock`) und die Lizenztexte bei jedem Update erneut prüfen, denn sie haben sich 2026 mehrfach geändert. `cargo-deny` kann die SPDX-Angabe der Crate prüfen. Sie enthält `LicenseRef-`-Bezeichner und braucht dafür eine eigene Regel.
7. **Embedded ausschließen oder getrennt behandeln.** Falls je ein Lesegerät-Build gewünscht ist, ist dafür die GPL oder die kommerzielle Lizenz nötig.

## Was Blatt konkret anzeigen und mitliefern muss

**Pflicht** (Royalty-free License):

- Über-Dialog „Über Blatt“, erreichbar aus dem obersten Menü der App (nicht nur über Tastenkürzel oder Kontextmenü), mit dem **`AboutSlint`-Widget**: `import { AboutSlint } from "std-widgets.slint";`. Bis es ein Menü gibt, gehört das Widget auf den Startbildschirm.
- Die Lizenzhinweise in Slints Quelltext nicht verändern (also kein Vendoring mit Patches).
- Slint nur eingebettet in die Anwendung verteilen, nicht allein.
- Blatts API enthält keine Slint-API.
- Keine Auslieferung auf Embedded-Geräten.

**Empfohlen** (nicht vom Lizenztext verlangt):

- Im Über-Dialog neben dem Widget ein **Textsatz**, der auch für Screenreader lesbar ist, etwa: „Die Oberfläche nutzt Slint unter der Slint Royalty-free License 2.0.“ mit Link auf <https://slint.dev/legal/royalty-free/>. (Ob das Widget selbst einen Text für Screenreader liefert, ist ungeprüft.)
- Ein Bereich „Lizenzen“ im Über-Dialog oder eine Datei `THIRD-PARTY-LICENSES` beim Programm: Blatt selbst (MIT OR Apache-2.0), Slint (Royalty-free 2.0, Abschnitte 2 und 3 verlinkt) und die Lizenzen und Copyright-Vermerke der übrigen Abhängigkeiten, erzeugt zum Beispiel mit `cargo-about`. (Seit dem 29. Dezember 2026 eingebaut, siehe [lizenzen.md](lizenzen.md).)
- Im Repository `LICENSE-MIT` und `LICENSE-APACHE` sowie ein kurzer Absatz im README oder in einer `NOTICE`-Datei: „Die Blatt-App nutzt Slint, das unter GPLv3, der Royalty-free License oder einer kommerziellen Lizenz steht. Offizielle Binaries nutzen die Royalty-free License. Wer Blatt weitergibt, wählt für Slint selbst eine Lizenz; proprietäre Weitergabe braucht dafür die Royalty-free- oder die kommerzielle Lizenz, Embedded-Geräte die GPLv3 oder die kommerzielle Lizenz.“
- Auf der Download-Seite und im README das unveränderte Logo „Made with Slint“ (Datei aus `logo/MadeWithSlint-*`, CC BY-ND 4.0).
- Im `CONTRIBUTING.md` die beiden Regeln aus Frage 6.

**Nicht nötig:** Registrierung, Meldung an SixtyFPS, Lizenzgebühr, Offenlegung des Blatt-Quelltexts (der ist ohnehin offen).

## Offene Punkte

Diese Punkte lassen sich aus den Texten nicht sicher beantworten. Eine kurze Mail an `info@slint.dev` (der Kontakt, den `LICENSE.md` für Lizenzfragen nennt) würde alle drei klären:

1. **Konto-Pflicht:** Muss man für die Royalty-free License ein Konto bei `account.slint.dev` anlegen (die Preisseite führt den Plan dorthin), oder genügt der Lizenztext im Repository?
2. **Plugin-Schnittstelle:** Ist eine Blatt-eigene Panel-Beschreibung, die die App intern auf Slint-Komponenten abbildet, mit „exposes the APIs“ vereinbar? Und wie sieht es aus, wenn Plugins später deklarative Oberflächen liefern?
3. **Weitergabe des unveränderten Binarys durch Dritte:** Genügt der `AboutSlint`-Dialog im Programm als Hinweis auch dann, wenn jemand anderes das Binary hostet?

## Hinweis: keine Rechtsberatung

Dieses Dokument fasst Lizenztexte zusammen, die ich am 21.12.2026 gelesen habe, und zieht daraus praktische Schlüsse für das Projekt. Es ist **keine Rechtsberatung**. Auslegungen, die der Wortlaut nicht ausdrücklich hergibt, sind als Einschätzung gekennzeichnet. Wo es um Geld, Haftung oder einen Streitfall gehen könnte, sollte eine Fachperson den Lizenztext prüfen oder SixtyFPS die Auslegung schriftlich bestätigen. Die Lizenztexte können sich ändern; maßgeblich ist immer der Text der Version, die tatsächlich ausgeliefert wird.
