# StarSync

StarSync verbindet ein Android-Telefon mit dem Desktop von [PinkStarOS](https://github.com/MadeByMoritz/PinkStarOS). Ohne Konto, ohne Cloud, ohne Root: Das Telefon hängt am USB-Kabel oder ist über Bluetooth gekoppelt, alles läuft zwischen den beiden Geräten.

Stand: **Version 0.3.0**. Was als geprüft gilt, lief im Android-Emulator (Android 10 bis 15); auf einem echten Telefon hat StarSync noch niemand ausprobiert. Die Verbindung über Bluetooth ist gebaut, aber noch nie über echten Funk gelaufen, siehe unten.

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

**Bildschirm zeigen** geht auch ohne App und ohne Kopplung, sobald USB-Debugging erlaubt ist: Rechte Maustaste ist „Zurück“, die mittlere „Start“, getippt wird mit der Tastatur des Rechners.

Von der Befehlszeile:

```sh
starsyncctl status
starsyncctl pair -            # „-“ genügt, wenn nur ein Telefon angeschlossen ist
starsyncctl send - foto.jpg
starsyncctl ring -
```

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
| Bluetooth über echten Funk | **nicht geprüft**: Dazu braucht es ein echtes Telefon und einen Rechner mit Bluetooth |
| Android 10, 11, 12, 13 und 14 | im Emulator je Version: App startet, Verbindung und Begrüßung, Bildschirmübertragung mit Wischen und abgeschaltetem Display, Ton (ab 11) |
| Anrufe als Benachrichtigung | **nicht geprüft**: der Emulator zeigt für einen nachgestellten Anruf keine Benachrichtigung |
| Echtes Telefon, Geräte einzelner Hersteller | **nicht geprüft** |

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
