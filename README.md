# StarSync

StarSync verbindet ein Android-Telefon mit dem Desktop von [PinkStarOS](https://github.com/MadeByMoritz/PinkStarOS). Ohne Konto, ohne Cloud, ohne Root: Das Telefon hängt am USB-Kabel oder ist über Bluetooth gekoppelt, alles läuft zwischen den beiden Geräten.

Stand: **Version 1.1.0**. Was als geprüft gilt, lief im Android-Emulator (Android 10 bis 15). Auf einem echten Telefon lief StarSync zum ersten Mal am 23. Dezember 2026, über Kabel und über Bluetooth; was dabei geprüft ist und was nicht, steht unten.

## Was es kann

| | |
|---|---|
| **Benachrichtigungen** | Benachrichtigungen des Telefons erscheinen als Benachrichtigungen des Desktops, mit Namen und Symbol der App. Wird eine am Rechner weggeklickt, verschwindet sie am Telefon, und umgekehrt. |
| **Zwischenablage** | Am Rechner Kopiertes liegt auch auf dem Telefon bereit. Vom Telefon kommt Text über „Teilen › An den Rechner senden“, über den Knopf in der App oder von selbst, solange der Bildschirm übertragen wird. |
| **Dateien und Links** | Vom Rechner aus dem Fenster oder mit `starsyncctl send`, vom Telefon über „Teilen“. Dateien landen in `Downloads/StarSync` beziehungsweise `Download/StarSync`, mit Prüfsumme, ohne je etwas zu überschreiben. |
| **Telefon suchen** | Das Telefon klingelt in voller Lautstärke, bis jemand „Stopp“ tippt. |
| **Mediensteuerung** | Das Telefon zeigt, was am Rechner läuft, und kann anhalten, fortsetzen und springen: als Benachrichtigung mit Knöpfen und in der App. |
| **Akkustand** | steht im Fenster und in `starsyncctl status`. |
| **Bildschirm zeigen** | Der Bildschirm des Telefons in einem Fenster, mit Ton. Maus, Mausrad und Tastatur bedienen das Telefon; das Display des Telefons kann dabei aus bleiben. Dafür muss auf dem Telefon nichts installiert sein. |

In **Orbit ab 1.4.0** gehört das Telefon zum Desktop: Solange eines verbunden ist, sitzt StarSync als Zeichen in der Leiste (Menü: Bildschirm zeigen, Datei senden, klingeln lassen), der Dateimanager und Starsnip haben „Ans Telefon senden“, und nach einer Bildschirmaufnahme bietet die Benachrichtigung es an. Kommt eine Datei an oder nicht, sagt es eine Benachrichtigung.

Über **Bluetooth** geht alles außer „Bildschirm zeigen“; das braucht das Kabel. Hängt das Telefon am Kabel, wird das Kabel benutzt.

Noch nicht enthalten: SMS, Anrufe annehmen oder ablehnen, Telefon als Touchpad. Was es nicht gibt, steht auch nicht in der Oberfläche.

## Voraussetzungen

- PinkStarOS oder ein anderes Debian 13 mit Orbit; das Paket bringt `adb`, `ffmpeg` und `pw-play` als Abhängigkeiten mit.
- Android 10 oder neuer. In den Entwickleroptionen des Telefons muss **USB-Debugging** eingeschaltet sein; beim ersten Anschließen fragt das Telefon, ob es dem Rechner traut. Ton beim Übertragen des Bildschirms gibt es ab Android 11; unter Android 11 blendet das Telefon dafür beim Start kurz ein Fenster ein.
- Für Bluetooth: Telefon und Rechner in den Bluetooth-Einstellungen koppeln und in der App „Bluetooth erlauben“. USB-Debugging ist dafür nicht nötig, die App muss aber auf dem Telefon sein (einmal per Kabel installieren oder die APK aus dem Release aufspielen).

## Benutzen

1. Telefon per USB anschließen und **StarSync** aus dem Startmenü öffnen.
2. Fehlt die App auf dem Telefon, bietet das Fenster **App installieren** an; sie kommt aus dem Paket, nicht aus einem Store.
3. **Koppeln**: Rechner und Telefon zeigen sechs Ziffern. Stimmen sie überein, auf beiden Seiten bestätigen. Erst danach geht irgendetwas hin oder her.
4. Auf dem Telefon in der App **Benachrichtigungen freigeben**, wenn sie am Rechner erscheinen sollen.

**Bildschirm zeigen** geht auch ohne App und ohne Kopplung, sobald USB-Debugging erlaubt ist: Rechte Maustaste ist „Zurück“, die mittlere „Start“, getippt wird mit der Tastatur des Rechners. Unter dem Bild liegen Zurück, Start, zuletzt benutzte Apps, leiser, lauter und das Display des Telefons aus und an.

**Schwarzes Bild beim Entsperren.** Android gibt die Seite, auf der PIN, Muster oder Passwort eingegeben werden, seit Android 12 an keine Kopie des Bildschirms, die ein Programm ohne Systemrechte macht; auch ein Bildschirmfoto bleibt dort schwarz. StarSync zeigt an der Stelle, was los ist: PIN oder Passwort lassen sich auf der Tastatur des Rechners tippen und mit Enter abschicken. Die Ziffern kommen als Tasten an, nicht als Klicks, es spielt also keine Rolle, ob das Telefon sein Nummernfeld mischt. Für jedes getippte Zeichen erscheint ein Punkt. Ein Muster lässt sich so nicht eingeben. Dasselbe Schwarz liefern Apps, die Aufnahmen verbieten (Banking, Passwortmanager); dort sagt es die Zeile unter dem Bild, Tippen und Klicken kommen weiter an. Bis Android 11 zeigt StarSync solche Seiten ganz normal.

Von der Befehlszeile:

```sh
starsyncctl status
starsyncctl pair -            # „-“ genügt, wenn nur ein Telefon angeschlossen ist
starsyncctl send - foto.jpg
starsyncctl ring -
starsync --send foto.jpg      # ohne Fenster ans verbundene Telefon; ohne Datei fragt ein Dialog
starsync --mirror             # gleich den Bildschirm des Telefons zeigen
```

Nach einem Update des Pakets übernimmt der neue Dienst von selbst, sobald gerade keine Datei unterwegs ist; eine Neuanmeldung ist dafür nicht mehr nötig.

## Wie es gebaut ist

| Teil | Sprache | Aufgabe |
|---|---|---|
| `starsyncd` | Rust | Dienst in der Sitzung: findet Telefone, hält die Verbindung, reicht Benachrichtigungen, Zwischenablage und Dateien weiter |
| `starsync` | Rust, Orbit Kit | Fenster: Telefone, Kopplung, Bildschirm des Telefons |
| `starsyncctl` | Rust | dasselbe von der Befehlszeile |
| App `de.madebymoritz.starsync` | Java | Gegenstück auf dem Telefon, 50 KB, ohne fremde Bibliotheken; enthält auch das Programm für die Bildschirmübertragung |

Android führt nur Programme für seine eigene Laufzeit aus, deshalb ist der Teil auf dem Telefon in Java geschrieben; alles auf dem Rechner ist Rust. Die App wird ohne Gradle allein mit den Werkzeugen des Android-SDK gebaut (`android/build.sh`).

- Über Bluetooth bietet die App einen seriellen Dienst (RFCOMM) an; der Rechner lässt sich von BlueZ damit verbinden. Darüber läuft dasselbe wie über das Kabel.
- Über USB läuft die Verbindung durch die Debugging-Brücke von Android (`adb`) zu einem lokalen Socket der App. Darin liegt TLS 1.3, bei dem beide Seiten ein selbst erzeugtes Zertifikat zeigen. Vertraut wird dem Fingerabdruck des Zertifikats, nachdem beide Nutzer die sechs Ziffern verglichen haben; der Schlüssel des Telefons liegt im Schlüsselspeicher von Android. Einzelheiten: [docs/PROTOKOLL.md](docs/PROTOKOLL.md).
- Für die Bildschirmübertragung startet der Rechner auf dem Telefon ein Programm als Benutzer der Debugging-Brücke. Es kopiert das Bild des Displays in einen H.264-Encoder, nimmt den Ton auf und speist Eingaben ein. Am Rechner dekodiert `ffmpeg`, der Ton geht an `pw-play`.

## Sicherheit

- Der Dienst lauscht auf keinem Netzwerkanschluss. Die Verbindung gibt es über das Kabel, solange USB-Debugging für diesen Rechner zugelassen ist, oder über Bluetooth zu einem Telefon, das mit dem Rechner gekoppelt ist. In beiden Fällen gilt darüber die eigene Kopplung von StarSync.
- Ohne Kopplung nimmt keine Seite etwas von der anderen an außer der Kopplungsanfrage. Entkoppeln wirkt sofort und auf beiden Seiten.
- Dateinamen vom Telefon bestimmen nie, wohin geschrieben wird; Unvollständiges und Dateien mit falscher Prüfsumme werden wieder entfernt. Links werden nur mit `http` oder `https` geöffnet.
- Was ein Passwortmanager als geheim markiert, geht nicht zum Telefon.
- Die App nimmt auf dem Telefon nur Verbindungen der Debugging-Brücke an, nicht von anderen Apps, und über Bluetooth nur von gekoppelten Geräten.

## Was geprüft ist

| | |
|---|---|
| USB: Kopplung, Benachrichtigungen, Zwischenablage, Dateien, Links, Klingeln, Akku | im Emulator mit Dienst und Fenster in einer Orbit-Sitzung, jeweils in beide Richtungen |
| Bildschirm zeigen: Bild, Ton, Antippen, Wischen, Tippen, Einfügen, Drehen, Display aus | im Emulator |
| Auf einem installierten PinkStarOS 1.0.3 (virtuelle Maschine, Telefon aus dem Emulator über `adb connect`) | Installation mit `pinkpkg install starsync`, Start des Dienstes mit der Anmeldung, Kopplung, Benachrichtigungen im Desktop, Fenster, Bildschirm zeigen |
| Mediensteuerung | automatischer Test mit nachgestelltem Abspieler; im Emulator mit der App: Titel erscheint, Pause und Weiter kommen am Abspieler an; mit VLC auf einem installierten PinkStarOS: „Pause“ vom Telefon hält die Wiedergabe an |
| Bluetooth, Seite des Rechners | automatischer Test: ein nachgestelltes BlueZ auf einem eigenen Bus und ein nachgestelltes Telefon, vom Finden des gekoppelten Geräts über die Verbindung bis zur Kopplung |
| Bluetooth, Seite des Telefons | im Emulator startet der Dienst und steht im Bluetooth-Stapel als „lauschend“; eine Verbindung darüber gab es nicht |
| Echtes Telefon, Kabel und Bluetooth über echten Funk | erster Lauf am 23. Dezember 2026 mit Version 0.3.0 (Rückmeldung des Nutzers, kein Protokoll): Das Telefon wird erkannt, die Kopplung und die Verbindung über Bluetooth funktionieren, der Bildschirm wird übertragen. Die Entsperrseite war schwarz, daher die Erklärung in 1.0.0. Modell und Android-Version sind nicht festgehalten |
| Schwarze Entsperrseite | in einem Emulator mit Verkaufs-Build (Android 15, Play-Store-Abbild, nicht debugfähig): Sperrbildschirm sichtbar, Entsperrseite schwarz, das Fenster erklärt es, PIN über die Tastatur und Enter entsperrt, danach ist das Bild wieder da; ausgeschalteter Bildschirm wird erklärt und per Klick geweckt |
| Geschützte Seiten bis Android 11 | im Emulator mit Android 11: die Seite „PIN bestätigen“ der Einstellungen ist mit 0.3.0 schwarz, mit 1.0.0 zu sehen |
| Android 10, 11, 12, 13 und 14 | im Emulator je Version: App startet, Verbindung und Begrüßung, Bildschirmübertragung mit Wischen und abgeschaltetem Display, Ton (ab 11) |
| Zeichen in der Leiste mit Menü, `starsync --send` und `--mirror`, Benachrichtigung nach dem Senden | im Emulator (Android 15) in einer Orbit-Sitzung mit Leiste: Menü öffnet den Bildschirm des Telefons, die gesendete Datei kommt an |
| Übernahme durch den neuen Dienst nach einem Update | mit laufendem Dienst: Programmdatei ersetzt, derselbe Prozess läuft danach mit der neuen Datei und antwortet |
| Anrufe als Benachrichtigung | **nicht geprüft**: der Emulator zeigt für einen nachgestellten Anruf keine Benachrichtigung |
| Geräte einzelner Hersteller, eigene Sperrbildschirme und Tastaturen der Hersteller | **nicht geprüft** |

## Bauen und prüfen

```sh
cargo fmt --check && cargo clippy --all-targets -- -D warnings && cargo test
cargo build --release
ANDROID_SDK_ROOT=… android/build.sh dist     # die App, mit build-tools 35.0.0 und JDK 21
cargo about generate about.hbs -o THIRD-PARTY-LICENSES
packaging/build.sh dist                       # das Debian-Paket
```

`cargo run -p starsync-mirror --example record -- SERIENNUMMER APP ORDNER schritt …` überträgt den Bildschirm ohne Fenster, führt Schritte aus (`tap:X,Y`, `text:…`, `shot:NAME`, …) und legt Bilder ab; so wurde die Übertragung im Emulator geprüft.

## Dank

Die Idee, ein Telefon so in den Desktop einzubinden, stammt von [KDE Connect](https://kdeconnect.kde.org/); die Idee, den Bildschirm allein über USB-Debugging zu übertragen und zu bedienen, von [scrcpy](https://github.com/Genymobile/scrcpy). StarSync übernimmt von beiden die Idee und keinen Code: Protokolle, Programme und App sind eigens geschrieben.

## Lizenz

[Moritz Open License 1.0](LICENSE). Die Programme enthalten Bibliotheken unter eigenen Lizenzen, aufgeführt in [`THIRD-PARTY-LICENSES`](THIRD-PARTY-LICENSES); im Quelltext dieses Repos liegt keine davon. Die App enthält keinen fremden Code.

Die frühere Vorstudie liegt unter [docs/VORSTUDIE-2026-12-18.md](docs/VORSTUDIE-2026-12-18.md).
