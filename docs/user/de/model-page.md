# Die Seite eines Modells

Ein Klick auf ein Modell unter „Modelle“ öffnet seine Seite. Sie enthält die Einstellungen genau
dieses Modells („Gilt nur für dieses Modell“) und eine Schätzung des Speichers, den es braucht.

![Die Seite eines Modells mit Gedächtnis (Kontext) und Speicherbedarf](../../images/model-detail.png)

Oben rechts wechseln „Einfach“ und „Experte“ den Detailgrad. „Einfach“ enthält die alltäglichen
Einstellungen, die hier beschrieben sind; „Experte“ zeigt zusätzlich die eigenen Einstellungen der
Engine und die Rohargumente.

## Der Kopf

Name des Modells, sein Zustand („Nicht geladen“ oder der Zustand, in dem es läuft, „mit …
Gedächtnis“) und:

- **Starten**, wenn kein Modell läuft; **Zu diesem Modell wechseln**, wenn ein anderes läuft;
  **Speichern und starten**, wenn etwas geändert wurde.
- **Entladen**: stoppt das Modell und gibt die Grafikkarte frei.

## Gedächtnis (Kontext)

Das „Gedächtnis“ ist, wie viel Text das Modell auf einmal im Blick hat: das Gespräch plus Dateien.
Mehr Gedächtnis braucht mehr GPU-Speicher. Der Wert steht in Tokens (ein Token ist etwas weniger
als ein Wort).

- Der Regler hat die Stufen **Chat**, **Bericht** und **Buch**. Die Zeile darunter sagt, was das
  fasst, zum Beispiel „Etwa … Wörter pro Anfrage, ein ganzes Buch.“
- **Genaue Größe (Tokens)** nimmt jede ganze Zahl bis zu dem, was das Modell liest.
- „Läuft gerade mit ….“ zeigt das Gedächtnis, mit dem das laufende Modell gestartet wurde, wenn es
  abweicht.

Bei einem Strata-Modell reicht der Regler bis zu dem, was die Modelldatei liest (bei Qwen3.8 Flash
Next und Swift 1.5 „256K“, 262.144 Tokens); auch ein eigenes Modell, das beim Hinzufügen vorbereitet
wurde. Das Pack hängt nicht vom Gedächtnis ab: Ein anderer Wert braucht nur einen Neustart. Ob es
passt, sagt die Schätzung daneben; ein langes Gedächtnis nimmt den Experten auf der Grafikkarte
Platz weg, das Modell läuft dann etwas langsamer.

Manche Engines bieten das Gedächtnis auf dieser Seite nicht an. Die Seite sagt dann „Diese Engine
bietet hier keine Gedächtnis-Einstellung an. Sie läuft mit dem Gedächtnis, mit dem das Modell
eingerichtet ist.“ Legt eine Experten-Einstellung das Gedächtnis fest, steht dort „Durch Rohargument
gesetzt“ mit einem Verweis auf „Experte“.

Apps können das Gedächtnis jedes Modells auslesen: siehe
[eine App verbinden](connect-apps.md#modellnamen).

## Voreinstellung

Die Voreinstellung fasst mehrere Engine-Einstellungen zusammen:

| Voreinstellung | Was sie tut |
| --- | --- |
| Qualität | Ein Gedächtnis-Cache in voller Genauigkeit, mit Vorausschau (MTP), wo das Modell sie hat. Die genauesten Antworten. |
| Ausgewogen | Kompakter Gedächtnis-Cache und Vorausschreiben (MTP). Fast gleiche Antworten, spürbar schneller, weniger Speicher. |
| Tempo | Wie Ausgewogen, schreibt aber weiter voraus. Am schnellsten. |

Die Vorausschau (MTP) ändert die Antworten nicht: Die Engine prüft jeden Vorschlag. Eine Modelldatei
ohne MTP-Kopf meldet „Diese Modelldatei hat keinen Vorausschau-Kopf (MTP).“ Läuft ein Modell ohne
seine Entwurfsschichten und ist „Schneller machen“ möglich, steht das oben auf der Seite, mit dieser
Schaltfläche im Hinweis. Jede Wahl zeigt, was sie
an GPU- und Arbeitsspeicher kostet. Wurde einer der gebündelten Werte unter „Experte“ geändert, zeigt
die Voreinstellung „Eigene Einstellungen“; „Auf „Ausgewogen“ zurück“ macht das rückgängig. Manche
Engines bieten keine Voreinstellungen; die Seite sagt das dann.

## Bilder verstehen (Vision)

Lässt das Modell Bilder in Anfragen lesen. Der Bildleser braucht zusätzlichen GPU-Speicher. Ein
Modell, das keine Bilder liest, meldet „Dieses Modell liest keine Bilder.“

## Nachdenken (Reasoning)

Manche Modelle denken vor der Antwort nach. „Aus“ antwortet sofort; „Kurz“ denkt kurz nach;
„Gründlich“ denkt so lange wie nötig, am besten bei schwierigen Aufgaben und langsamer. Das ist der
Standard für Anfragen, die keine Stufe nennen; eine App kann in jeder Anfrage eine andere Stufe
verlangen. Ein Modell, das nicht nachdenkt, sagt das; eine Engine ohne diese Einstellung sagt „Apps
können es in jeder Anfrage verlangen, oder das Modell entscheidet selbst.“

## Die Speicherschätzung

Die Karte rechts („Speicher“, „Schätzung“) zeigt, wie Modell, Gedächtnis und Engine die Grafikkarte
und den Arbeitsspeicher füllen, neben dem, was andere Programme belegen. Ihr Urteil:

| Urteil | Bedeutung |
| --- | --- |
| Passt | Alles passt auf die Karte, … frei. |
| Jetzt nicht genug frei | Passt auf die leere Karte, aber andere Programme belegen gerade zu viel. |
| Größer als die Grafikkarte | Die Engine legt den Rest in den Arbeitsspeicher. Es läuft, langsamer. |
| Passt nicht | … zu viel. |

Unter „Auswege“ bietet die Karte Lösungen an, etwa „Gedächtnis auf …“ (ein kleineres Gedächtnis, das
passt) oder „Rest in den Arbeitsspeicher“. Die Schätzung beruht auf der Dateigröße, den Einstellungen
und dem Speicher, den der PC meldet; sie bleibt eine Schätzung, bis das Modell gelaufen ist.

vLLM nimmt sich beim Start immer einen festen Anteil der Karte; die Karte wirkt darum fast voll, wie
klein das Modell auch ist.

## Änderungen übernehmen

Eine Änderung wirkt nicht sofort. Die Leiste unten nennt sie („Gedächtnis 128K → 200K“) und bietet:

- **Übernehmen und neu starten**: speichert und startet das laufende Modell mit den neuen
  Einstellungen neu. „Neustart etwa … s“ sagt, wie lange; „Gedächtnis wird vorher gesichert“ heißt,
  das Gespräch bleibt erhalten.
- **Speichern**: für ein Modell, das nicht läuft; gilt beim nächsten Start.
- **Verwerfen**: vergisst die Änderung.

## Die übrigen Karten

- **Engine**: der Build, der diese Modelldatei liest. Eine andere Wahl fragt erst nach („Engine
  wechseln?“); die Tempo-Historie beginnt auf der neuen Engine von vorn.
- **Datei**: wo die Modelldatei liegt, mit „Pfad kopieren“.
- **Rezept**: getestete Einstellungen für dieses Modell, auf einem genannten PC gemessen. „Diese
  Einstellungen verwenden“ merkt sie vor; übernommen werden sie mit der Leiste.
- **Stromkosten**: eine Schätzung je 1M Antwort-Tokens, sobald ein Strompreis eingetragen ist.

## Experte

„Experte“ zeigt die eigenen Einstellungen der Engine: Speicherplatzierung, KV-Cache-Präzision,
spekulatives Dekodieren, parallele Slots, Reasoning-Budget, Sampling, den Vision-Projektor, die
Rohargumente, die Kontext-Probe und die Namen des Modells, darunter den Namen für Apps. Das ist für
alle, die die Engine kennen. Ein Rohargument, das die App selbst setzt (Port, Gedächtnis,
Modelldatei), wird mit einem Satz abgelehnt, der sagt, wo es stattdessen hingehört. Eine Option, die
llama.cpp nicht mehr hat (etwa `--no-mmap`), wird mit der Option abgelehnt, die sie ersetzt
(`--load-mode none`). Bei vLLM wird ein `--tool-call-parser`, dessen Token der Tokenizer des Modells
nicht hat (etwa `mistral`, das `[TOOL_CALLS]` braucht), mit diesem Token abgelehnt: vLLM würde damit
nicht starten.
