# Einstellungen

„Einstellungen“ (unter „Erweitert“ in der Seitenleiste) hat zwei Ansichten. **Einfach** zeigt die
Abschnitte für jeden Tag. **Experte** fügt drei weitere hinzu und zeigt neben jeder Einstellung ihren
Namen in der Konfigurationsdatei. Umschalten mit den Reitern „Einfach“ und „Experte“ oben rechts;
der „Detailgrad“ im Menü oben links in der Seitenleiste ist derselbe Schalter und gilt auch für die
Modellseiten.

Eine Einstellung mit „Neustart nötig“ wirkt nach einem Neustart des Hintergrunddienstes; „Beim
nächsten Modellstart“ wirkt, wenn das nächste Mal ein Modell startet.

## Ansicht „Einfach“

### Allgemein

- **Sprache**: „Automatisch“ (folgt Windows), „English“ oder „Deutsch“. Gilt für das Fenster und das
  Symbol im Infobereich.
- **Beim Anmelden starten**: startet Inference Brain beim Anmelden an Windows im Infobereich, ohne
  ein Fenster zu öffnen. Das Modell lädt erst bei der ersten Anfrage.
- **Letztes Modell sofort laden**: lädt beim Start der App gleich das zuletzt genutzte Modell, statt
  auf eine Anfrage zu warten. Belegt dann sofort GPU-Speicher.
- **Standardmodell**: lädt, wenn noch kein Modell gewählt wurde.
- **Ersatzmodell**: lädt, wenn ein Modell gestoppt wird oder ein Start fehlschlägt. „Keins“ für
  keins.
- **Modellordner**: wo Modelldateien ohne vollständigen Pfad gesucht werden. „Ändern…“ wählt einen
  anderen Ordner; Modelle, deren Dateien nicht im neuen Ordner liegen, erscheinen dann als „Nicht auf
  diesem PC“.
- **Modellliste exportieren**: „Exportieren…“ schreibt die Liste der Modelle, Engines und
  Voreinstellungen als Datei, ohne Pfade, Schlüssel oder Passwörter, zum Weitergeben oder
  Aufbewahren.
- **Version**: die installierte Version. „Nach Updates suchen“ fragt sofort nach der neuesten;
  „Aktualisieren“ installiert sie ([Aktualisieren](install-windows.md#aktualisieren)).
- **Automatisch nach Updates suchen**: fragt einmal am Tag bei GitHub nach und meldet, wenn es eine neue
  Version gibt. Installiert wird nur auf Klick.

### Darstellung

„Erscheinungsbild“ („System“ folgt Windows) und „Größe“ („Kompakt“, „Standard“, „Groß“), die das
ganze Fenster sofort skaliert.

### Verbindung

- **Adresse**: die Adresse für Apps, mit „Adresse kopieren“.
- **Schlüssel**: „Schlüssel anzeigen“, „Schlüssel kopieren“. **„Neu erzeugen …“** erzeugt einen
  neuen Schlüssel: Jede App mit dem alten ist ausgesperrt, bis sie den neuen bekommt. Der
  Hintergrunddienst prüft unter Umständen weiter den alten Schlüssel, bis er neu startet; „Jetzt neu
  starten“ erledigt das (und beendet das laufende Modell).
- **Schlüssel nötig**: ob Apps den Schlüssel senden müssen. Das wird beim Start des
  Hintergrunddienstes festgelegt; „Experte“ zeigt, wo.
- **Im Heimnetz erreichbar**: ob andere Geräte die Adresse erreichen. Standard ist „Nein“: nur
  dieser PC.
- **Dienst beenden**: beendet den Hintergrunddienst und alle Modelle. Apps verlieren die Verbindung,
  bis er wieder gestartet wird (über den Startbildschirm oder beim Öffnen der App).

### Schlaf und Gedächtnis

- **Gedächtnis beim Wechsel sichern**: Vor einem Wechsel oder einer GPU-Ausleihe wird das Gespräch
  gesichert und danach zurückgeholt; das Modell antwortet dann, ohne alles neu zu lesen. Das geht bei
  Engines, die ihren Zustand sichern können (llama.cpp, Strata).
- **Bei Leerlauf schlafen legen**, mit **Leerlaufzeit bis zum Schlafen**: gibt den Grafikspeicher
  frei, wenn niemand fragt. Die nächste Anfrage weckt das Modell; Laden dauert trotzdem eine Weile.
  Die Zeile darunter sagt, wie das laufende Modell schläft (manche Engines entladen und vergessen das
  Gespräch).
- **Gesicherte Gespräche**: wie viele aufbewahrt werden („Höchstens“) und wie viel Platz sie belegen
  dürfen.
- **Ordner**: wo die gesicherten Gespräche liegen.

### GPU-Ausleihe

Welche Apps die Grafikkarte gerade geliehen haben („Gerade verliehen“). Ein anderes Programm auf
diesem PC kann Inference Brain um die Karte bitten; das Modell macht dann Platz und kommt zurück,
wenn die Ausleihe endet.

### Energie

Der Strompreis („Preis eintragen“, „Preis ändern“), für die Kosten auf den Seiten „Aktivität“ und
„Energie“.

### Zugangsdaten

- **Hugging Face**: ein Token, nur für geschützte Modelle nötig. Liegt in der
  Windows-Anmeldeinformationsverwaltung, nie in einer Datei, und wird hier nie angezeigt. „Wert
  setzen …“, „Entfernen …“.
- **Weitere Quelle**: ein benanntes Geheimnis, auf das ein Modell verweisen kann.

### API

Für Programme, die mit Inference Brain sprechen:

- **OpenAI-Adresse**: die Basisadresse, mit „Basisadresse kopieren“. Sie bleibt über einen
  Modellwechsel gleich.
- **Die zwei Routen**, die eine App braucht: `GET /v1/models` (die Namen, die ein Client senden darf)
  und `POST /v1/chat/completions` (die Chat-Anfrage).
- **Schlüssel**: der API-Schlüssel, mit „Schlüssel anzeigen“ und „Schlüssel kopieren“.
- **Kopieren und ausführen**: „Eine Chat-Anfrage“ und „Ein Python-Client“, fertig mit der eigenen
  Adresse und dem eigenen Modell. Der Schlüssel steht nie im Beispiel.

In der Ansicht „Experte“ kommen dazu, was das Feld `model` bewirkt, die Steuerschnittstelle mit
ihren Routen, „Der Status über den Socket“ als weiteres Beispiel und wo die vollständige Referenz
steht. Siehe [eine App verbinden](connect-apps.md)
und [for agents](../../integrations/for-agents.md) (englisch).

### Diagnose

- **Diagnosepaket**: **„Paket erstellen …“** schreibt eine ZIP-Datei für eine Fehlermeldung in einen
  gewählten Ordner. Sie wird nirgends hochgeladen. „Anfrageverlauf einschließen“ und „Logs
  einschließen“ lassen sich anhaken. Bekannte Geheimnisse werden entfernt, Logs können trotzdem
  privaten Text enthalten: das Paket vor dem Weitergeben durchsehen. Siehe
  [Fehlerbehebung](troubleshooting.md#ein-diagnosepaket-erstellen).
- **Konfiguration prüfen**: „Prüfen“ liest die Konfiguration und prüft sie, ohne ein Modell zu
  laden. „Alle Modelle streng prüfen“ prüft auch jedes Modell. Ein Modell, dessen Datei fehlt, lässt
  sich von hier archivieren.

## Ansicht „Experte“

„Experte“ fügt hinzu:

- **Gateway** (der öffentliche Port vor den Engines): **Port** (Standard 8081; ein Wechsel trennt
  verbundene Apps), **Mindestlaufzeit vor Wechsel**, **Wechsel pro Minute** (0 heißt ohne Grenze)
  und **Größte Anfrage**.
- **Freigabe-Sidecar**: ein zweites, kleines Modell neben dem Hauptmodell, etwa zum Prüfen von
  Aktionen. Es startet und stoppt mit dem Hauptmodell.
- **Hooks vor dem Start**: Aufrufe an ein anderes Programm auf diesem PC, das die Grafikkarte belegt,
  gesendet bevor ein Modell startet, damit es sie freigeben kann.

Die übrigen Abschnitte zeigen in der Ansicht „Experte“ den Konfigurationsnamen jeder Einstellung und
ein paar Details mehr, etwa wo „Schlüssel nötig“ festgelegt wird.
