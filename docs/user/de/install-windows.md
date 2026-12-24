# Unter Windows installieren, aktualisieren und deinstallieren

Der Windows-Installer ist eine unsignierte Vorschau für Windows 11 auf einem 64-Bit-PC
(x86-64); unter Windows 10 wurde sie noch nicht ausprobiert. Er installiert für das eigene Benutzerkonto und braucht keine Administratorrechte.

## Installieren

1. **Die Dateien besorgen.** Entweder wurden sie zugeschickt, oder sie liegen auf der Seite
   [Releases](https://github.com/mgeldi/inference-brain/releases) des Projekts. Es sind drei:
   `inference-brain-<version>-x86_64-windows-setup.exe` (der Installer),
   `inference-brain-<version>-x86_64-windows-portable.zip` (dieselben Programme ohne Installer) und
   `SHA256SUMS.txt` (Prüfsummen).
2. **Die Dateien prüfen (empfohlen).** PowerShell im Ordner mit den Dateien öffnen und
   `Get-FileHash -Algorithm SHA256 .\*.exe, .\*.zip` ausführen. Jede Prüfsumme muss mit der in
   `SHA256SUMS.txt` übereinstimmen. Weicht eine ab: die Datei nicht ausführen.
3. **Den Installer starten.** Weil die Vorschau nicht codesigniert ist, zeigt Windows SmartScreen
   „Der Computer wurde durch Windows geschützt“. „Weitere Informationen“ wählen, dann „Trotzdem
   ausführen“.
4. Fehlt die WebView2-Laufzeit, lädt der Installer sie herunter. Der Installer spricht auf einem
   deutschen Windows Deutsch, sonst Englisch.
5. **„Inference Brain“ starten**, über das Startmenü. Das Fenster öffnet die Einrichtung
   ([der erste Start](first-start.md)), und im Infobereich unten rechts in der Taskleiste erscheint
   ein Symbol.

**Fenster und Symbol.** Das Fenster zu schließen blendet es nur aus: Inference Brain läuft im
Infobereich weiter, und Apps können es weiter nutzen. Ein Klick auf das Symbol oder „Fenster öffnen“
in seinem Menü holt das Fenster zurück. „Beenden“ im Menü des Symbols stoppt alles, auch das
laufende Modell. Im Menü lassen sich außerdem das Modell starten und stoppen, Modelle wechseln, die
Logs öffnen und „Beim Anmelden starten“ ein- und ausschalten.

**Beim Anmelden starten** ist nach der Einrichtung eingeschaltet: Inference Brain startet dann mit
Windows und wartet im Infobereich. Das Modell lädt bei der ersten Anfrage. Ausschalten unter
Einstellungen, Allgemein, „Beim Anmelden starten“, oder im Menü des Symbols.

## Wo Inference Brain was ablegt

| Was | Wo |
| --- | --- |
| Die Programme (`inference-brain.exe`, `ib.exe`, `uninstall.exe`, Lizenzdateien) | `%LOCALAPPDATA%\Inference Brain\` |
| Modelle, Engines, Downloads und Logs | `%LOCALAPPDATA%\InferenceBrain\` (Modelle in `models\`, Logs in `logs\`) |
| Die Einstellungen und die Modellliste der App | `%LOCALAPPDATA%\inference-brain\` |
| Eine selbst geschriebene Modellliste (freiwillig) | `%APPDATA%\inference-brain\catalog.toml` |
| Der Schlüssel für Apps | Windows-Anmeldeinformationsverwaltung, Einträge `InferenceBrain/...` |

Einen Pfad wie `%LOCALAPPDATA%\InferenceBrain` in die Adresszeile des Explorers tippen, um ihn zu
öffnen. Modelldateien, die aus einem anderen Ordner hinzugefügt wurden, bleiben, wo sie sind;
Inference Brain kopiert sie nicht. Den Modellordner ändert Einstellungen, Allgemein, „Modellordner“.

## Aktualisieren

Die App sieht einmal am Tag nach, ob es eine neue Version gibt. Wenn ja, meldet sie es, und unten in der
Seitenleiste steht „Version … ist da“:

1. Dort **„Aktualisieren“** drücken. „Was ist neu“ öffnet die Seite der Version.
2. **„Jetzt aktualisieren“** drücken. Die App lädt den Installer und vergleicht seine
   SHA-256-Prüfsumme mit der, die zur Version veröffentlicht ist. Weichen sie ab, wird nichts installiert.
3. Die App schließt sich, der Installer läuft ohne Fragen, und die App startet wieder.

Ein geladenes Modell wird dabei entladen, laufende Anfragen enden. Wird der Dialog während des Downloads
geschlossen, lädt die App weiter, und „Jetzt installieren“ im selben Dialog installiert später. Solange in
der App eine Installation oder ein Modell-Download läuft, wartet das Update: danach noch einmal starten.

„Nach Updates suchen“ in den Einstellungen, Allgemein, sieht sofort nach. „Automatisch nach Updates
suchen“ schaltet den täglichen Blick aus. Gefragt wird GitHub nach der neuesten Version; über dich und
deine Modelle wird nichts gesendet.

Von Hand geht es auch: Inference Brain über das Symbol im Infobereich beenden („Beenden“) und den
Installer der neuen Version starten, wie oben (SmartScreen fragt wieder). Das portable ZIP wird nur von
Hand aktualisiert.

Der Installer ersetzt die Programme. Modelle, Engines, Einstellungen, Logs und der Schlüssel
bleiben, wo sie sind.

Engines werden getrennt aktualisiert, in der App: Der Bildschirm „Engines“ zeigt
„Aktualisieren“, wenn eine neuere getestete Version bereitsteht ([Engines](engines.md)).

## Deinstallieren

1. Inference Brain über das Symbol im Infobereich beenden („Beenden“).
2. Windows-Einstellungen, Apps, Installierte Apps öffnen, „Inference Brain“ suchen und
   deinstallieren. Oder `uninstall.exe` in `%LOCALAPPDATA%\Inference Brain\` ausführen.
3. Der Deinstaller hat ein Kästchen: **„Auch Modelle, Engines und Einstellungen löschen“**. Es ist
   anfangs nicht angehakt.

| Kästchen nicht angehakt | Kästchen angehakt |
| --- | --- |
| Programme, Verknüpfungen und der Eintrag für „Beim Anmelden starten“ werden entfernt. Modelle, Engines, Logs, Einstellungen und Modellliste bleiben; eine spätere Installation findet sie wieder. | Dasselbe, und zusätzlich die Ordner `%LOCALAPPDATA%\InferenceBrain`, `%LOCALAPPDATA%\inference-brain` und `%APPDATA%\inference-brain`, der Steuerordner der App in `%ProgramData%` (`IB-` und ein Code des Kontos) und die Webdaten des Fensters. |

Auch mit Haken bleiben zwei Dinge:

- **Modelldateien aus anderen Ordnern.** Wer sie nicht mehr braucht, löscht sie selbst.
- **Der Schlüssel für Apps** in der Windows-Anmeldeinformationsverwaltung. Zum Entfernen die
  Anmeldeinformationsverwaltung öffnen, Windows-Anmeldeinformationen, und die Einträge entfernen,
  die mit `InferenceBrain/` beginnen.

Eine stille Deinstallation (`uninstall.exe /S`) löscht nie Daten.

## Neu anfangen

Eine neue Installation nutzt, was eine frühere in den Ordnern oben zurückgelassen hat, auch die
eingestellten Ports; der Installer weist darauf hin, wenn er sie findet. Für einen Neuanfang gibt
es zwei Wege:

- **Mit gesetztem Häkchen deinstallieren** („Auch Modelle, Engines und Einstellungen löschen“),
  danach neu installieren.
- **Die Daten löschen und die Installation behalten.** Inference Brain über das Symbol im
  Infobereich beenden, dann in PowerShell
  `& "$env:LOCALAPPDATA\Inference Brain\ib.exe" uninstall-data` ausführen (bei einem anderen
  Installationsordner dessen Pfad nehmen). Der Befehl listet nur die Ordner auf. Mit `--yes`
  löscht er sie samt Inhalt: Modelle, Engines, Logs und Einstellungen.

Der Schlüssel für Apps und Modelldateien aus anderen Ordnern bleiben in beiden Fällen. Der nächste
Start öffnet wieder die Einrichtung.

## Das portable ZIP

Das ZIP enthält dieselben zwei Programme ohne Installer. Entpacken, `inference-brain.exe` starten.
Zum Entfernen zuerst in den Einstellungen „Beim Anmelden starten“ ausschalten, dann den Ordner
löschen. Modelle und Einstellungen liegen in denselben Ordnern wie oben.

## Linux

Der Code unterstützt Linux, das Linux-Paket dieser Version wurde aber noch nicht wieder geprüft.
Die Schritte stehen in
[install from the release package](../../operation.md#install-from-the-release-package) (englisch).
Eine Kopie, die mit `install.sh --user` installiert wurde, aktualisiert sich aus dem Fenster wie oben.
Eine eigenständig laufende Tray-App (`ib app`) behält die alte Version, bis sie neu gestartet wird. Jede
andere Installation meldet die neue Version und wird so aktualisiert, wie sie installiert wurde.

Weiter: [der erste Start](first-start.md).
