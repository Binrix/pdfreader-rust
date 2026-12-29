# Pipeline: Programme für Windows, Linux und macOS

Stand: 29. Dezember 2026

Nach jedem Push baut GitHub Blatt für alle drei Systeme und lässt die Tests laufen. Beschrieben ist das in [build.yml](../.github/workflows/build.yml). Ändert ein Push nur die Dokumentation, passiert nichts.

## Herunterladen

Auf GitHub unter [Actions](https://github.com/Binrix/pdfreader-rust/actions) den obersten Lauf öffnen und ganz unten bei „Artifacts“ die Datei wählen. Dafür muss man bei GitHub angemeldet sein. Die Dateien bleiben 90 Tage liegen.

| Datei | Für |
| --- | --- |
| `Blatt-windows-x64.exe` | Windows 10 und 11, ohne Installation |
| `Blatt-macos.zip` | Macs mit Apple- und mit Intel-Prozessor, ab macOS 11 |
| `Blatt-linux-x64.tar.gz` | Linux mit glibc 2.39 oder neuer, etwa Ubuntu 24.04 |

Von Hand starten lässt sich ein Lauf auf derselben Seite unter „Build“ → „Run workflow“.

## Auf dem Mac öffnen

Die App ist nicht bei Apple angemeldet, das kostet 99 Dollar im Jahr. macOS öffnet eine heruntergeladene Kopie deshalb nicht einfach so:

1. `Blatt-macos.zip` entpacken und `Blatt` in den Ordner „Programme“ ziehen.
2. Blatt öffnen. macOS lehnt ab; die Meldung schließen.
3. In den Systemeinstellungen unter „Datenschutz & Sicherheit“ bei Blatt auf „Dennoch öffnen“ klicken und bestätigen.

Das ist nach jeder neuen Kopie nötig. Im Terminal geht es mit einem Befehl:

```sh
xattr -d -r com.apple.quarantine /Applications/Blatt.app
```

Auf dem Mac selbst gebaut, fragt macOS nicht. Dafür braucht es Rust und die Xcode-Werkzeuge; die App liegt danach in `target/Blatt.app`:

```sh
packaging/macos/build.sh target
```

## Auf Linux öffnen

```sh
tar -xf Blatt-linux-x64.tar.gz && ./blatt
```

## Aufbau

Zwei Aufgaben laufen nebeneinander, jede auf allen drei Systemen. Scheitert ein System, bauen die anderen weiter, und die Programme gibt es auch dann, wenn ein Test fehlschlägt.

| Aufgabe | Was |
| --- | --- |
| `build` | Release-Build, Verpacken, zehn Sekunden starten, Hochladen |
| `test` | `cargo test --workspace` |

- **Windows:** Die Laufzeit von Visual C++ ist mit eingebaut (`crt-static`). Ohne das verlangt das Programm `vcruntime140.dll`, die nicht auf jedem PC liegt.
- **macOS:** `packaging/macos/build.sh` baut für beide Prozessoren, verbindet sie zu einem Programm und macht daraus eine App. Unterschrieben ist sie nur ohne Namen; ganz ohne startet auf Apple-Prozessoren nichts.
- **Linux und macOS** werden gepackt, weil GitHub beim Hochladen die Rechte der Dateien verliert.
- **Rust** kommt in der Version aus `rust-toolchain.toml`. Verwendet werden nur Aktionen von GitHub selbst.
- **Zwischenspeicher:** Übersetzte Abhängigkeiten bleiben liegen, bis sich `Cargo.lock` ändert.
- **Fehler** stehen auch auf der Seite des Laufs unter „Annotations“ (`.github/tell-why.sh`). Das ganze Protokoll zeigt GitHub nur Angemeldeten.

## Geprüft

Am 29. Dezember 2026, mit den ersten vier Läufen:

- **Programme:** Alle drei bauen und laufen zehn Sekunden, ohne sich zu beenden. Unter Linux geschah das ohne echten Bildschirm (Xvfb). Bedient oder angesehen hat sie dort noch niemand, auch nicht auf dem Mac.
- **Tests:** auf allen drei Systemen bestanden.
- **Gefunden:** Seit der Lizenzliste ließ sich Blatt unter Linux und macOS nicht mehr übersetzen. Das ist behoben.
- **Dauer:** rund 5 bis 15 Minuten.

## Bekannte Lücken

- **Keine Unterschrift** eines Entwicklers. Auch Windows warnt deshalb vor der heruntergeladenen Datei („Weitere Informationen“ → „Trotzdem ausführen“).
- **Kein Installationsprogramm und keine Veröffentlichung:** Die Dateien sind zum Ausprobieren da.
- **PDFs mit Doppelklick öffnen** geht auf dem Mac nicht. Der Finder übergibt die Datei anders als Windows, und das wertet Blatt noch nicht aus. In das Fenster ziehen oder über „Open“ wählen.
- **Drucken** fehlt unter Linux und macOS, siehe [drucken.md](drucken.md).
- **Linux:** Vor einer Weitergabe ist noch eine Lizenzfrage zu klären, siehe [lizenzen.md](lizenzen.md#offen).
- Der Pixeltest läuft nicht mit, er braucht OpenGL.
- **Macs sind bei GitHub manchmal knapp.** Findet sich 15 Minuten lang keiner, bricht der Lauf mit „not acquired by Runner“ ab. Dann auf der Seite des Laufs „Re-run failed jobs“ wählen.
