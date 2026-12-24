# Der Startbildschirm

„Start“ ist der erste Eintrag der Seitenleiste. Er zeigt das laufende Modell, wie schnell es
antwortet, welchen Speicher es belegt und die Werte, die Apps brauchen.

![Der Startbildschirm mit einem laufenden Modell](../../images/home-running-model.png)

## Die Seitenleiste

Die Seitenleiste enthält die zwei Bildschirme für jeden Tag, „Start“ und „Modelle“, und unter
„Erweitert“ die Bildschirme „Rollen“, „Engines“, „Aktivität“, „Energie“ und „Einstellungen“. Unten:

- eine **Speicheranzeige** für GPU und Arbeitsspeicher (RAM). „Knapp: nur noch … frei“ warnt, dass
  wenig übrig ist;
- die Karte des **aktuellen Modells** mit seinem Zustand; ein Klick öffnet „Start“.

Das Menü oben links in der Seitenleiste enthält Design, Kontrast, Sprache („Automatisch“,
„English“, „Deutsch“), den „Detailgrad“ („Einfach“ oder „Experte“), „Logs öffnen“,
„Terminal-Ansicht öffnen“, „Fenster ausblenden“ und „Inference Brain beenden“. Das Suchfeld darunter
(„Modelle suchen“, Strg K) findet Modelle, Seiten und Aktionen.

## Der Kopf: das Modell und seine Knöpfe

Oben steht das laufende Modell mit seinem Zustand:

| Zustand | Bedeutung |
| --- | --- |
| Bereit | Das Modell antwortet. |
| Lädt | Das Modell wird auf die Karte geladen. |
| Holt Gedächtnis zurück | Das Modell läuft und bekommt sein gesichertes Gespräch zurück. |
| Schläft | Das Modell wurde entladen, damit die Karte frei ist; die nächste Anfrage weckt es. |
| GPU verliehen | Eine andere App hat die Grafikkarte geliehen. |
| Gestoppt / Nicht geladen | Kein Modell läuft. |
| Fehlgeschlagen | Das Modell hat sich unerwartet beendet oder ist nicht gestartet. „Warum?“ und „Logs öffnen“ sagen mehr. |

Die Knöpfe wechseln mit dem Zustand: „Modell starten“, „Modell wechseln“, „Modell aufwecken“,
„Abbrechen“, „GPU zurückholen“, „Erneut versuchen“. „Weitere Aktionen“ enthält „Modell stoppen“,
„Modell neu starten“, „Zum Ersatzmodell wechseln“ und „Logs öffnen“.

Unter dem Kopf zeigt der Streifen des laufenden Modells sein Gedächtnis (Kontext), **Tokens/s**
(Antworttempo), die Anfragen der letzten Stunde und **Erster Token** (wie lange es dauert, bis die
Antwort beginnt). „nicht gemeldet“ heißt: Die Engine nennt diesen Wert nicht.

## Verbinden

Die Karte „Verbinden“ enthält die drei Werte, die jede OpenAI-kompatible App braucht:

- **Adresse**: zum Beispiel `http://127.0.0.1:8081/v1`. „Adresse kopieren“.
- **Modell**: der Name, den eine App sendet. „+N“ heißt, das Modell antwortet auch unter anderen
  Namen; mit der Maus darüberfahren zeigt sie. „Modellnamen kopieren“.
- **Schlüssel**: verdeckt; „Schlüssel anzeigen“ zeigt ihn kurz, „Schlüssel kopieren“ kopiert ihn.

Die Werte stehen fest, bevor ein Modell läuft; Apps lassen sich also jederzeit einrichten. Die Zeile
unter der Karte sagt, wann das Modell antwortet, zum Beispiel „Das Modell schläft, damit die GPU frei
ist. Die erste Anfrage weckt es, das dauert einen Moment.“ Während einer Pause steht dort, dass
Anfragen abgewiesen werden.

**Testnachricht**: „Testen“ schickt eine kurze Nachricht an die Adresse und zeigt die Antwort. Nichts
wird gespeichert. „Eigener Text …“ erlaubt einen eigenen Text.

Mehr: [eine App verbinden](connect-apps.md).

## Antworttempo

„Antworttempo (Dekodierung)“ zeigt, wie viele Tokens pro Sekunde das Modell geschrieben hat, über
„5 Min.“ oder „1 Std.“: „Mittel“, „Spitze“, „Gemessene Anfragen“ und das Prompt-Tempo. „Als Tabelle“
zeigt die Zahlen. Das Diagramm läuft von selbst weiter: Ein Punkt ist eine fertige Anfrage, die Linie
ist der Trend, und solange eine Antwort geschrieben wird, zeigen „Jetzt“ und das Ende der Linie ihr
Tempo. Es ist dasselbe Diagramm wie in der [Aktivität](activity.md). Eine Engine, die kein Tempo meldet (etwa FreeToken), zeigt „Diese Engine
meldet kein Tempo“ und stattdessen die Anfragen, die Inference Brain selbst gezählt hat.

## Speicher

Die Karte „Speicher“ zeigt, wo das Modell liegt:

- **Grafikspeicher**: belegt von der Gesamtgröße der Karte. Die Farben des Balkens: „Modell“ (der
  Anteil des geladenen Modells), „Andere Apps“ (Windows und die übrigen Programme), „Belegt“ (wenn
  sich der Anteil nicht trennen lässt) und während einer Ausleihe der verliehene Teil.
- **Arbeitsspeicher**: was die Prozesse des Modells im RAM halten: die Engine, ihr Cache und die
  Gewichte, die nicht auf die Karte passen.
- **Auf der Platte, gestreamt** / **Auf der Platte, bei Bedarf gelesen**: Gewichte, die auf der
  Platte bleiben und bei Bedarf gelesen werden. Schnelle Platten zählen hier. „nichts – alles liegt
  in GPU und Arbeitsspeicher“, wenn nichts auf der Platte liegt.
- **Gedächtnis belegt**: wie viel vom Gedächtnis (Kontext) des Modells das Gespräch gefüllt hat, der
  höchste Stand seit dem Laden.

Unter Windows meldet der Grafiktreiber nicht, wie viel Speicher jedes Programm belegt. Inference Brain
zeigt den Anteil des geladenen Modells trotzdem: Es misst, wie weit der freie Speicher der Karte
beim Laden gefallen ist, und nimmt sonst die eigene Schätzung.

Mehr: [Laden, stoppen, wechseln, schlafen und aufwecken](running-models.md#was-die-speicherbalken-zeigen).

## Ausleihe der Grafikkarte und Zuletzt

„Ausleihe der Grafikkarte“ zeigt, ob eine andere App die Grafikkarte geliehen hat. Solange sie
verliehen ist, macht das Modell Platz; endet die Ausleihe, lädt es wieder und bekommt sein
Gedächtnis zurück. „GPU zurückholen“ beendet die Ausleihe sofort (die andere App kann dabei Arbeit
verlieren).

„Zuletzt“ listet, was geschehen ist: gestartet, gestoppt, schlafen gelegt, gewechselt, verliehen.
„Alle anzeigen“ öffnet [Aktivität](activity.md).

## Wenn der Hintergrunddienst nicht antwortet

Inference Brain betreibt einen Hintergrunddienst (Daemon), der die Arbeit macht; das Fenster zeigt
ihn nur an. Antwortet er nicht mehr, erscheint der Hinweis „Der Hintergrunddienst (Daemon) antwortet
nicht“ mit „Erneut versuchen“ und „Logs öffnen“. Wurde er absichtlich gestoppt (Einstellungen,
Verbindung, „Dienst beenden“), sagt der Startbildschirm das und bietet an, ihn wieder zu starten.
