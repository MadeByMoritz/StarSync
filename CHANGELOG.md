# Änderungen

## 1.1.0 · 23. Dezember 2026

StarSync wird Teil des Desktops (mit Orbit ab 1.4.0) und ist in PinkStarOS 1.1 bei der Installation wählbar.

- **Zeichen in der Leiste.** Solange ein Telefon verbunden ist, zeigt die Leiste ein Zeichen dafür. Das Menü nennt das Telefon und bietet „Bildschirm zeigen“, „Datei senden“ und „Klingeln lassen“; ein Klick öffnet das Fenster.
- **Senden ohne Fenster.** `starsync --send datei …` schickt Dateien ans verbundene Telefon, ohne das Fenster zu öffnen; ohne Datei fragt ein Dialog danach. Der Dateimanager, Starsnip und die Bildschirmaufnahme von Orbit benutzen das („Ans Telefon senden“). Ist kein Telefon verbunden, öffnet sich das Fenster und sagt es.
- **Benachrichtigung nach dem Senden:** Datei angekommen oder nicht angekommen, mit dem Namen des Telefons.
- **`starsync --mirror`** zeigt gleich den Bildschirm des Telefons.
- **Nach einem Update übernimmt der neue Dienst von selbst.** Bisher lief bis zur nächsten Anmeldung die alte Version weiter. Jetzt bemerkt der Dienst, dass seine Programmdatei ersetzt wurde, und startet sich neu, sobald keine Datei unterwegs ist.

Die App für Android ist unverändert bis auf die Versionsnummer.

## 1.0.0 · 23. Dezember 2026

Die erste Version, die auf einem echten Telefon gelaufen ist (über Kabel und über Bluetooth).

- **Schwarzes Bild beim Entsperren wird erklärt.** Android gibt die Seite für PIN, Muster oder Passwort seit Android 12 an keine Kopie des Bildschirms, die ohne Systemrechte entsteht; das Fenster blieb dort schwarz. Jetzt steht an der Stelle, dass das Telefon gesperrt ist und dass PIN oder Passwort auf der Tastatur des Rechners getippt werden können, mit einem Punkt je getipptem Zeichen. Die Ziffern kommen als Tasten an: Ein gemischtes Nummernfeld stört nicht.
- **Ausgeschalteter Bildschirm:** Das Fenster sagt es, ein Klick oder eine Taste weckt das Telefon.
- **Bis Android 11** werden geschützte Seiten (Entsperrseite, Apps, die Aufnahmen verbieten) jetzt mit übertragen. Ab Android 12 lässt das System das für Programme ohne Systemrechte nicht mehr zu; bei einem ganz schwarzen Bild sagt es die Zeile unter dem Bild.
- **Die Knöpfe unter dem Bild stehen in einer Reihe**, mit Zeichen statt Wörtern (die Wörter erscheinen, wenn der Zeiger darauf ruht).
- Die Übertragung meldet dem Rechner, ob das Telefon gesperrt und ob sein Bildschirm an ist (neue Paketart 5, siehe `docs/PROTOKOLL.md`).

## 0.3.0 · 23. Dezember 2026

- **Mediensteuerung.** Das Telefon zeigt, was am Rechner läuft (Titel und Interpret aus jedem Abspieler, der sich nach MPRIS meldet), als Benachrichtigung mit Knöpfen und in der App, und kann anhalten, fortsetzen und zum nächsten oder vorigen Stück springen. Im Fenster von StarSync abschaltbar.

## 0.2.2 · 23. Dezember 2026

- **Geprüft auf Android 10 bis 15.** App, Verbindung und Bildschirmübertragung liefen im Emulator auf jeder dieser Versionen; die Übertragung nimmt je nach Version andere Wege im System.
- **Ton unter Android 11.** Android 11 lässt nur aufnehmen, wer im Vordergrund ist und sich als App ausweist. Beim Start der Übertragung erscheint dort deshalb für einen Augenblick ein Fenster der Shell und verschwindet wieder. Bekommt die Übertragung keinen Ton, sagt sie es jetzt, statt still zu bleiben. Unter Android 10 gibt es vom System her keinen Ton.
- Ein Anruf erscheint am Rechner als Benachrichtigung (bisher blieben alle laufenden Vorgänge auf dem Telefon). Im Emulator nicht nachstellbar, daher ungeprüft.
- Der Test des Dienstes mit nachgestelltem Telefon prüft jetzt auch Dateien in beide Richtungen.

## 0.2.1 · 23. Dezember 2026

Nach dem ersten Lauf auf einem installierten PinkStarOS (in einer virtuellen Maschine, mit dem Telefon aus dem Emulator):

- Der Dienst startet jetzt mit der Sitzung über XDG-Autostart. Die systemd-Unit aus 0.1.0 und 0.2.0 hing an einem Ziel, das Orbit nicht erreicht, und wäre nie gestartet worden. Läuft der Dienst nicht, startet ihn das Fenster.
- Ton bei „Bildschirm zeigen“: `pw-play` bekam die Daten in einer Form, die es ablehnt; der Ton blieb aus. Behoben.
- Das Fenster mit dem Bildschirm des Telefons richtet seine Höhe nach dem Bildschirm des Rechners.

## 0.2.0 · 23. Dezember 2026

- **Bluetooth:** Die App bietet einen seriellen Dienst an, der Rechner verbindet sich über BlueZ mit gekoppelten Telefonen, die ihn haben. Darüber läuft alles außer der Bildschirmübertragung; das Kabel hat Vorrang. Geprüft mit nachgestelltem BlueZ und Telefon, nicht über echten Funk.
- Das Fenster nennt die Verbindungsart und bietet „Bildschirm zeigen“ nur am Kabel an.
- Die App zeigt bei gekoppelten Rechnern den Anfang des Fingerabdrucks, damit gleichnamige zu unterscheiden sind.
- Der Handschlag hat ein Zeitlimit von acht Sekunden.

## 0.1.0 · 23. Dezember 2026

Die erste lauffähige Version.

- Verbindung über USB (Debugging-Brücke), TLS 1.3 mit Zertifikaten auf beiden Seiten, Kopplung über sechs Ziffern.
- Benachrichtigungen des Telefons auf dem Desktop, Entfernen in beide Richtungen.
- Zwischenablage in beide Richtungen.
- Dateien und Links in beide Richtungen.
- Telefon suchen, Akkustand.
- Bildschirm des Telefons in einem Fenster, mit Ton, Maus und Tastatur; Display des Telefons abschaltbar.
- Dienst `starsyncd`, Fenster `starsync`, Befehlszeile `starsyncctl`, App für Android ab Version 10.

Geprüft im Android-Emulator mit Android 15. Nicht enthalten: Bluetooth.
