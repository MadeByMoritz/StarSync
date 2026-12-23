# Die Protokolle von StarSync

Zwei getrennte Verbindungen. Die erste läuft über das Kabel oder über Bluetooth, die zweite (Bildschirm) nur über das Kabel.

## 1. Die Verbindung zwischen Dienst und App (Version 1)

Über das Kabel: durch die Debugging-Brücke (`adb forward`) zum Socket `localabstract:starsync`. Die App nimmt dort nur Verbindungen an, deren Gegenseite als Benutzer der Debugging-Brücke (UID 2000) oder als root läuft.

Über Bluetooth: Die App bietet den seriellen Dienst (RFCOMM) mit der Nummer `7df55810-8565-4013-8469-5e55af4760ba` an, nur für gekoppelte Geräte. Der Rechner meldet bei BlueZ ein Profil mit dieser Nummer an (`org.bluez.ProfileManager1`, Rolle `client`), ruft für jedes gekoppelte Gerät, das den Dienst nennt, `ConnectProfile` auf und bekommt den Socket über `Profile1.NewConnection`. Besteht zum selben Telefon schon eine Verbindung über das Kabel, wird die über Bluetooth wieder geschlossen.

Was auf der Verbindung gesprochen wird, ist in beiden Fällen dasselbe.

### Verschlüsselung und Vertrauen

- TLS 1.3. Das Telefon ist der Server, der Rechner der Client; **beide** zeigen ein Zertifikat (ECDSA P-256, selbst signiert).
- Im Handschlag wird jedes Zertifikat angenommen. Er beweist nur, dass die Gegenseite den Schlüssel zu ihrem Zertifikat hat. Ob ihr vertraut wird, entscheidet danach der **Fingerabdruck**: SHA-256 über das Zertifikat (DER), hexadezimal.
- **Kopplungscode:** beide Fingerabdrücke als Text, der kleinere zuerst, aneinandergehängt; davon SHA-256; die ersten acht Bytes als Zahl (Big Endian) modulo 1 000 000, sechsstellig. Beide Seiten zeigen ihn; ein Dritter in der Mitte hätte ein anderes Zertifikat und damit einen anderen Code.
- Gekoppelt ist, wenn **beide** Seiten `pair` gesagt haben. Wer der anderen Seite schon vertraut, sagt es bei jedem Verbindungsaufbau von selbst; so merkt jede Seite, wenn die andere die Kopplung aufgehoben hat. Bis dahin wird außer `hello`, `pair`, `unpair`, `ping` und `pong` nichts beachtet.
- Der Schlüssel des Telefons liegt im Schlüsselspeicher von Android, der des Rechners in `$XDG_STATE_HOME/starsync/key.pem` (nur für den Benutzer lesbar).

### Rahmen

Innerhalb von TLS: vier Bytes Länge (Big Endian, über Art und Inhalt), ein Byte Art, dann der Inhalt. Höchstens 1 MiB.

| Art | Inhalt |
|---|---|
| 0 | eine Nachricht als JSON (UTF-8) mit dem Feld `t` |
| 1 | ein Stück einer Datei: vier Bytes Nummer der Übertragung, dann Daten (höchstens 60 KiB) |

### Nachrichten

| `t` | Richtung | Felder | Bedeutung |
|---|---|---|---|
| `hello` | beide | `v`, `id`, `name`, `kind` | erste Nachricht; bei anderer Version `v` wird getrennt |
| `pair` | beide | | „mein Nutzer will mit dir gekoppelt sein“ |
| `unpair` | beide | | hebt das Vertrauen auf beiden Seiten auf |
| `ping`, `pong` | beide | | |
| `sync` | Rechner → Telefon | | bittet um Akkustand und alle sichtbaren Benachrichtigungen |
| `battery` | Telefon → Rechner | `level`, `charging` | |
| `notification` | Telefon → Rechner | `key`, `package`, `app`, `title`, `text`, `time`, `clearable`, `icon` | `icon`: kleines PNG in Base64, höchstens 24 KiB |
| `notification_gone` | Telefon → Rechner | `key` | |
| `dismiss` | Rechner → Telefon | `key` | Benachrichtigung am Telefon entfernen |
| `clipboard` | beide | `text` | höchstens 512 KiB |
| `ring` | Rechner → Telefon | `on` | |
| `url` | beide | `url` | nur `http` und `https` |
| `media` | Rechner → Telefon | `player`, `title`, `artist`, `playing` | was am Rechner läuft; ohne Titel: nichts |
| `media_do` | Telefon → Rechner | `action` | `play_pause`, `next` oder `previous` |
| `file` | beide | `id`, `name`, `size` | kündigt eine Datei an; ihre Stücke folgen als Rahmen der Art 1 |
| `file_end` | beide | `id`, `sha256` | Ende und Prüfsumme |
| `file_ok`, `file_err` | Antwort | `id`, `why` | angekommen oder nicht |
| `file_cancel` | Sender | `id` | abgebrochen |

Unbekannte Nachrichten werden übergangen, damit neuere Versionen Neues hinzufügen können. Nicht weitergegeben werden: Benachrichtigungen der App selbst, laufende Vorgänge, Gruppen-Zusammenfassungen und alles, was Android als geheim führt.

## 2. Die Bildschirmübertragung

Der Rechner kopiert die App als Datei nach `/data/local/tmp/starsync.apk` und startet daraus

```
CLASSPATH=/data/local/tmp/starsync.apk app_process / de.madebymoritz.starsync.mirror.Main SOCKET [max=N] [bitrate=N] [fps=N] [audio=0|1] [off=0|1]
```

Das Programm liest von seiner Eingabe eine Zeile mit einem zufälligen Wort, wartet auf `localabstract:SOCKET` auf genau eine Verbindung, die mit diesem Wort beginnt, und endet mit ihr. Das Wort verhindert, dass ein anderes Programm auf dem Rechner den weitergeleiteten Anschluss benutzt; es steht in keiner Befehlszeile.

Pakete in beide Richtungen: ein Byte Art, vier Bytes Länge (Big Endian), Inhalt.

**Vom Telefon**

| Art | Inhalt |
|---|---|
| 1 | JSON: `width`, `height` (Größe des Bildes), `device_width`, `device_height`, `rotation`, `name`; erneut nach jedem Drehen |
| 2 | Video: acht Bytes Zeit (µs), ein Byte Merker (1 Konfiguration, 2 Schlüsselbild), dann H.264 (Annex B) |
| 3 | Ton: acht Bytes Zeit (µs), dann PCM, 16 Bit, Stereo, 48 kHz |
| 4 | Text, der auf dem Telefon kopiert wurde |
| 5 | Zustand, ein Byte: Bit 0 das Telefon ist gesperrt, Bit 1 sein Bildschirm ist an; am Anfang und bei jeder Änderung |

**Zum Telefon**

| Art | Inhalt |
|---|---|
| 1 | Berührung: Aktion (0 ab, 1 auf, 2 Bewegung, 3 Abbruch), Finger, `x`, `y`, Breite, Höhe des Bildes (je 16 Bit) |
| 2 | Taste: 0 gedrückt oder 1 losgelassen, Tastennummer von Android (32 Bit), Umschalttasten (32 Bit), Wiederholung |
| 3 | Text zum Tippen (UTF-8) |
| 4 | Mausrad: `x`, `y`, Breite, Höhe, `dx`, `dy` in 120steln einer Raste |
| 5 | Befehl: 1 Zurück, 2 Start, 3 Apps, 4 Ein/Aus, 5 lauter, 6 leiser, 7 aufwecken, 8 Menü, 9 Display aus, 10 Display an, 11 Benachrichtigungen zeigen, 12 Leisten schließen |
| 6 | Zwischenablage setzen: ein Byte (1 = gleich einfügen), dann Text |
| 7 | um ein Schlüsselbild bitten |

Das Programm benutzt Teile von Android, die nicht zur öffentlichen Schnittstelle gehören (Bild des Displays kopieren, Eingaben einspeisen, Display abschalten). Jeder dieser Schritte wird zur Laufzeit gesucht und kann auf einer Android-Version oder bei einem Hersteller fehlen; geprüft sind Android 10 bis 15 im Emulator.
