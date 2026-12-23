# Änderungen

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
