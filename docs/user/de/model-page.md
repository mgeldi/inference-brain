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

Jede Engine nimmt das Gedächtnis beim Start (llama.cpp, vLLM, NInfer, FreeToken, Strata, PolyStrata
und Edge0), darum bewegt sich der Regler auf jeder Modellseite, und eine Änderung gilt ab dem nächsten
Start (ein laufendes Modell startet dafür neu). Der Regler endet bei der Länge, die der Kopf des
Modells selbst nennt: die GGUF-Datei eines Modells von llama.cpp, Strata oder PolyStrata, die
`config.json` eines Ordners für vLLM oder FreeToken, das Skelett eines Edge0-Ordners (262.144 Tokens
bei Edge0 145B, „256K“). Nennt die Datei keine Länge, bietet der Regler seine ganze Leiter, und
**Genaue Größe (Tokens)** nimmt jede ganze Zahl, die die Engine annimmt. Bietet eine Engine das
Gedächtnis nicht an, sagt die Seite „Diese Engine bietet hier keine Gedächtnis-Einstellung an. Sie
läuft mit dem Gedächtnis, mit dem das Modell eingerichtet ist.“; heute tut das keine. Legt eine
Experten-Einstellung das Gedächtnis fest, steht dort „Durch Rohargument gesetzt“ mit einem Verweis
auf „Experte“.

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

Lässt das Modell Bilder in Anfragen lesen. Der Bildleser braucht zusätzlichen GPU-Speicher. Jedes
Modell, das Bilder lesen kann, hat diesen Schalter, zum Ein- und zum Ausschalten. Die Zeile
darunter sagt, was dahinter steht:

| Zeile | Was sie bedeutet |
| --- | --- |
| „Liest Bilder in Anfragen. Der Bildleser braucht … GPU-Speicher.“ | Bilder sind an. |
| „Aus. Eingeschaltet braucht der Bildleser … GPU-Speicher.“ | Bilder sind aus, und der Bildleser ist schon auf diesem PC. |
| „Aus. Beim Einschalten wird der Bildleser geladen (…); danach braucht er so viel GPU-Speicher.“ | Der Bildleser ist noch nicht da. Das Einschalten lädt ihn herunter. |
| „Aus. Beim Einschalten wird der Bildleser dieses Modells gesucht und geladen.“ | Die App sucht neben der Modelldatei und in der Quelle, aus der das Modell kam. |
| „Liest Bilder in Anfragen. Der Bildleser startet mit dem ersten Bild und belegt sonst keinen GPU-Speicher.“ | Bilder sind an, bei einer Engine, die den Bildleser erst bei Bedarf startet (Strata). |
| „Aus. Eingeschaltet startet der Bildleser mit dem ersten Bild und belegt sonst keinen GPU-Speicher.“ | Bilder sind aus, der Bildleser ist schon auf diesem PC, und Strata startet ihn bei Bedarf. |
| „Aus. Beim Einschalten wird der Bildleser geladen (…); er startet mit dem ersten Bild und belegt sonst keinen GPU-Speicher.“ | Der Bildleser ist noch nicht da, und Strata startet ihn bei Bedarf, sobald er da ist. |
| „Nimmt Bilder in Anfragen an. Der Bildleser braucht zusätzlichen GPU-Speicher.“ | Die Größe des Bildlesers ist nicht bekannt, ein oder aus. |
| „Aus. Ob diese Modelldatei einen Bildleser enthält, ist hier nicht bekannt; ohne ihn startet das Modell mit Bildern womöglich nicht.“ | Bei einer Engine, deren Bildleser in der Modelldatei steckt (NInfer). |

Der Unterschied liegt bei der Engine: llama.cpp hält den Bildleser auf der Grafikkarte, solange das
Modell läuft; deshalb nennen seine Zeilen den GPU-Speicher, den er braucht. Strata startet den
Bildleser mit dem ersten Bild und beendet ihn nach zwei Minuten ohne Bild, er belegt sonst keinen
GPU-Speicher (bei voller Karte liest er auf dem Prozessor); nur ein Strata-Modell, das zwei oder mehr
Anfragen gleichzeitig verarbeitet (`--batch` oder `--slots` ab 2), hält ihn auf der Karte, und dann
nennen die Zeilen den Speicher wieder.

Der Schalter ist eine Änderung wie die anderen: Die Leiste führt „Bilder an“ oder „Bilder aus“ auf
und, wo der Bildleser erst heruntergeladen werden muss, „Bilder an · lädt …“. Ein laufendes Modell
startet dafür neu, und die Leiste sagt das vorher („Übernehmen und neu starten“, „Neustart etwa …
s“, „Gedächtnis wird vorher gesichert“). Während der Bildleser geladen wird, zeigt die Leiste
„Bildleser wird geladen · … von …“ mit einem Fortschrittsbalken; danach folgt der Neustart. Die
Schätzung rechts rechnet den Bildleser schon mit.

Lässt sich kein Bildleser finden, sagt die Leiste „Für dieses Modell wurde kein Bildleser gefunden.
Die Projektor-Datei (mmproj-….gguf) wählen.“ und bietet **„Datei wählen…“** an: Die gewählte Datei
wird genutzt und die Änderung noch einmal gesendet. Weitere Meldungen: „Dieser Strata-Installation
fehlt das Bildleser-Programm (strata-vision). Strata unter Engines installieren, dann Bilder
einschalten.“ und, wenn der Download selbst scheiterte, „Der Bildleser ließ sich nicht laden. Details
stehen in den Logs.“ Jeder andere Fehler sagt „Ein Fehler ist aufgetreten. Details stehen in den
Logs.“ mit **„Logs öffnen“**; ein Abbruch sagt nichts und lässt die Änderung vorgemerkt. Ein
Bildleser, der erst gefunden werden muss, zeigt „Bildleser wird gesucht …“, bis die Bytes zu kommen
beginnen. Wurden mit dem Schalter andere Änderungen übernommen und scheiterte nur der Schalter,
startet das Modell trotzdem mit ihnen neu, und die Leiste sagt „Die übrigen Änderungen sind
übernommen; Bilder wurden nicht umgeschaltet.“ mit dem Grund; die Bilder-Änderung bleibt vorgemerkt
und lässt sich erneut versuchen.

Zwei Fälle haben keinen Schalter, und die Zeile sagt, warum:

- „Diese Engine liest keine Bilder.“ (PolyStrata, Edge0: ihr Server weist ein Bild auf allen drei
  Schnittstellen ab)
- „Kein Schalter: Diese Engine entscheidet anhand des Modells, ob sie Bilder liest.“ (vLLM, FreeToken)

Ein Modell, das Bilder liest, trägt in der [Modellliste](models.md) das Etikett „Bilder“. Schickt
eine App ein Bild an ein Modell, bei dem Bilder aus sind, wird sie mit einem Satz abgewiesen, der
diesen Schalter nennt; das Ereignis steht unter [Aktivität](activity.md) als „… hat ein Bild
erhalten, das es nicht liest“.

## Nachdenken (Reasoning)

Manche Modelle denken vor der Antwort nach. „Aus“ antwortet sofort; „Kurz“ denkt kurz nach;
„Gründlich“ denkt so lange wie nötig, am besten bei schwierigen Aufgaben und langsamer. Das ist der
Standard für Anfragen, die keine Stufe nennen; eine App kann in jeder Anfrage eine andere Stufe
verlangen. Ein Modell, das nicht nachdenkt, sagt das.

Wie eine Engine es nimmt, ist verschieden, und die Seite folgt der Engine:

| Engine | Wahl | Was die Startzeile bekommt |
| --- | --- | --- |
| llama.cpp, NInfer | Aus, Kurz, Gründlich | den Modus und das Budget des Nachdenkens |
| Strata, PolyStrata | Aus, Kurz, Gründlich | die Stufe (`--reasoning-effort`, „Gründlich“ ist die höchste) |
| Edge0 | Aus, Kurz, Gründlich | die Stufe als Wort der eigenen Kommandozeile der Engine (`--strata-arg --reasoning-effort <Stufe>`; „Gründlich“ ist das `high` der Engine) |
| vLLM | Aus, An | die Standard-Schlüsselwörter der Chat-Vorlage (`--default-chat-template-kwargs '{"enable_thinking": …}'`) |
| FreeToken | keine | nichts: „FreeToken hat beim Start keine Einstellung für das Nachdenken. Apps können es in jeder Anfrage verlangen, oder das Modell entscheidet selbst.“ |

Bei den Engines mit Stufen ist „Kurz“ die Stufe `low` und „Gründlich“ die höchste, die die Engine
hat. vLLM kennt nur An und Aus: Die Seite sagt „Diese Engine kennt das Nachdenken nur als An oder
Aus, ohne Stufen.“ Sie schreibt das Schlüsselwort `enable_thinking`, das die Chat-Vorlagen der
Qwen3-Familie lesen; eine Vorlage, die ein anderes Schlüsselwort liest, bewegt es nicht, und eine
Zeile mit eigenen Schlüsselwörtern bleibt unter Experte. Eine Zeile, die nichts festlegt, zeigt
„Nicht festgelegt: es gilt der Standard der Engine“, und das Modell entscheidet. Apps können das
Nachdenken auf jeder Engine in jeder Anfrage verlangen; die Anfrage geht diesem Standard vor.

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
