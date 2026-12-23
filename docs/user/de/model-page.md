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

Bei einem erkannten Basalt-Pack zeigt die Dateikarte die kompatible Basalt-Version aus dem Katalog. Die Speicherschätzung gibt an, ob die gewählten Einstellungen auf diesen PC passen.

## Gedächtnis (Kontext)

Das „Gedächtnis“ ist, wie viel Text das Modell auf einmal im Blick hat: das Gespräch plus Dateien.
Mehr Gedächtnis braucht mehr GPU-Speicher. Der Wert steht in Tokens (ein Token ist etwas weniger
als ein Wort).

- Der Regler hat die Stufen **Chat**, **Bericht** und **Buch**, bei einer Million Tokens für ein
  Modell, das so weit reicht, auch **Bücherregal**. Der Wert steht als „256K“, „512K“ oder „1M“.
  Die Zeile darunter sagt, was das fasst, zum Beispiel „Etwa … Wörter pro Anfrage, ein ganzes Buch.“
  oder „…, mehrere Bücher.“
- **Genaue Größe (Tokens)** nimmt jede ganze Zahl bis zu dem, was das Modell liest, oder bis zum Ende
  des erweiterten Gedächtnisses, wo eines angeboten wird (siehe unten).
- „Läuft gerade mit ….“ zeigt das Gedächtnis, mit dem das laufende Modell gestartet wurde, wenn es
  abweicht.

Bei einem Strata-Modell beginnt der Regler bei dem, was die Modelldatei liest (bei Qwen3.8 Flash
Next und Swift 1.5 „256K“, 262.144 Tokens); auch ein eigenes Modell, das beim Hinzufügen vorbereitet
wurde, und geht darüber hinaus, wo die Seite ein erweitertes Gedächtnis anbietet (siehe unten). Das
Pack hängt nicht vom Gedächtnis ab: Ein anderer Wert braucht nur einen Neustart. Ob es passt, sagt
die Schätzung daneben; ein langes Gedächtnis nimmt den Experten auf der Grafikkarte Platz weg, das
Modell läuft dann etwas langsamer.

Jede Engine nimmt das Gedächtnis beim Start (llama.cpp, vLLM, NInfer, FreeToken, Strata, PolyStrata,
Edge0 und Basalt), darum bewegt sich der Regler auf jeder Modellseite, und eine Änderung gilt ab
dem nächsten Start (ein laufendes Modell startet dafür neu).

Der Regler endet bei der Länge, die der Kopf des
Modells selbst nennt, oder weiter, wo ein erweitertes Gedächtnis angeboten wird (siehe unten): die
GGUF-Datei eines Modells von llama.cpp, Strata oder PolyStrata, die `config.json` eines Ordners für
vLLM oder FreeToken, das Skelett eines Edge0-Ordners (262.144 Tokens bei Edge0 145B, „256K“, ohne
dass etwas Längeres angeboten wird). Nennt die Datei keine Länge, bietet der Regler seine ganze Leiter, und
**Genaue Größe (Tokens)** nimmt jede ganze Zahl, die die Engine annimmt.

Bei Basalt-v2-Packs liest die App die Kontextlänge direkt aus der Datei. Für Inkling 2 Mini
Uncensored bietet der Regler **1M** (1.048.576 Tokens) auch dann an, wenn du das Pack bereits
hinzugefügt hast. Diese Stufe nutzt den nativen Kontext ohne YaRN.

Der Regler zeigt Tokens pro Anfrage. Unter Basalt 0.6 gilt die gewählte Grenze für jede einzelne Anfrage. Bei 128K sind das auch für mehrere gleichzeitige Anfragen jeweils 131.072 Tokens. Ältere Basalt-Versionen teilen den Startwert standardmäßig auf die Slots auf. Im Editor sind bis zu 1.048.576 Tokens
pro Anfrage einstellbar. Welche Länge tatsächlich läuft, hängt vom Pack, seinen RoPE-Einstellungen
und dem verfügbaren Speicher ab. Überschreitet eine Anfrage ihr Slotlimit, antwortet die Engine mit HTTP 400 und nennt
das Limit.

Bietet eine Engine das
Gedächtnis nicht an, sagt die Seite „Diese Engine bietet hier keine Gedächtnis-Einstellung an. Sie
läuft mit dem Gedächtnis, mit dem das Modell eingerichtet ist.“; heute tut das keine. Legt eine
Experten-Einstellung das Gedächtnis fest, steht dort „Durch Rohargument gesetzt“ mit einem Verweis
auf „Experte“.

### Gedächtnis über die trainierte Länge hinaus

Wie weit der Regler geht, hängt vom Modell ab. Er endet dort, wo die Hersteller des Modells es
reichen lassen (bei den Qwen-Karten ist „bis zu 1.000.000 Tokens erweiterbar“ die Stufe „1M“, die
Vierfach-Stufe ihres Rezepts), nie dort, wo eine Engine bloß könnte.

- **Ein Modell, dessen Datei eine lange Länge nennt** (524.288 oder 1.048.576 Tokens), hat den
  längeren Regler mit den Stufen „512K“ und „1M“. Nichts ist markiert: Das ist die eigene Länge des
  Modells.
- **Ein Modell, für das ein erweitertes Gedächtnis angeboten wird.** Für manche Modelle und Engines
  ist beschrieben, wie sich das Gedächtnis über die Länge hinaus dehnen lässt, für die das Modell
  trainiert wurde (YaRN-Skalierung).
  - Der Regler geht dann hinter einer Markierung bei dieser Länge weiter, mit den Stufen des
    Doppelten und des Vierfachen der Länge, für die das Modell trainiert wurde: „512K“ und „1M“ bei
    den meisten, „64K“ und „128K“ bei Qwen3 4B bis 32B (trainiert für „32K“, die Datei nennt
    „40K“). Die Stufen hinter der Markierung stehen kursiv, und der Wert trägt die Marke
    „Erweitert“, solange das Gedächtnis gedehnt ist.
  - Die Zeile unter dem Regler nennt die Länge, für die das Modell trainiert wurde („Über die 32K
    hinaus, für die das Modell trainiert wurde.“), und sagt, wer die Erweiterung beschreibt.
    „Seine Hersteller beschreiben diese Erweiterung …“, „Die Hersteller der Engine beschreiben
    diese Erweiterung für dieses Modell … und nennen sie experimentell“ oder „Mit diesem Modell
    und dieser Engine bis … gemessen“, jeweils mit dem YaRN-Faktor, und „Bei sehr langen
    Unterhaltungen können die Antworten trotzdem schlechter werden.“
  - Nennt die Quelle nur, wie weit das Gedächtnis reicht, und keinen Faktor (die Karte von Qwen3
    Coder), ist der Faktor errechnet, und die Zeile sagt es: „(YaRN; die Hersteller nennen keinen
    Faktor, ×4 ist hier errechnet)“.
  - Die Modellkarte wird zitiert, wo sie so weit reicht wie das eigene Dokument der Engine. Die
    Infoblase neben „Gedächtnis“ nennt zusätzlich, wo die Erweiterung beschrieben ist, und dass sie
    die Antworten auch in kurzen Unterhaltungen leicht verändert.
  - Eine Stufe hinter der Markierung braucht kein Flag und keine Experten-Einstellung: Die Leiste
    unten („Speichern“ oder „Übernehmen und neu starten“, solange das Modell läuft) schreibt die
    Einstellung, und bei einem Strata-Modell nennt die Seite, was dazugehört („Zusätzlich gesetzt:
    … des Gedächtnis-Zwischenspeichers bleiben auf der GPU, der Rest liegt im Arbeitsspeicher.“).
  - Schiebt man den Regler zurück auf die trainierte Länge oder darunter, entfällt die Dehnung
    wieder. Ein- oder Ausschalten startet das Modell neu und beginnt seine gespeicherte
    Unterhaltung von vorn; eine bei einer Million Tokens gespeicherte Unterhaltung ist groß (bei
    Strata etwa 14 GB, gegen die 16 GB, die die App standardmäßig aufhebt) und verdrängt ältere
    gespeicherte Unterhaltungen.
- **Ein Modell, über dessen eigene Länge hinaus nichts bekannt ist**, etwa Edge0 145B, endet bei
  dieser Länge. Bei der letzten Stufe sagt die Seite „Ein längeres Gedächtnis ist für dieses Modell
  nicht belegt.“
- **Ein Modell, dessen Hersteller ein längeres Gedächtnis beschreiben, das diese Engine nicht
  anbietet** (etwa ein Qwen3-Modell unter vLLM oder FreeToken), endet bei der Länge, die seine Datei
  nennt. Bei der letzten Stufe sagt die Seite „Für dieses Modell ist ein längeres Gedächtnis
  beschrieben, aber diese Engine bietet es nicht an.“
- **Eine Modelldatei, die ihre Rope-Skalierung schon selbst mitbringt** (ein Fine-Tune oder eine
  Neukonvertierung, deren Kopf eine andere Ausgangslänge nennt), bekommt keine Erweiterung obendrauf:
  Die Einstellung des Produkts würde die der Datei ersetzen. Der Regler endet bei der Länge, die die
  Datei nennt, und die Seite sagt „Ein längeres Gedächtnis ist für dieses Modell nicht belegt.“
- **Eine von Hand gedehnte Zeile** unter „Experte“ (Rope-Skalierungs-Wörter in ihren Argumenten)
  steht dort, wo sie ist, mit der Marke „Erweitert“, und das Öffnen der Seite ändert nichts. Sind
  ihre Wörter nicht das, was der Regler schreibt, sagt die Seite „Von Hand unter Experte erweitert.
  Der Regler ändert nur das Gedächtnis.“ Dasselbe gilt für Rope-Skalierungs-Wörter, die eine
  Voreinstellung setzt: Der Regler nimmt nie Wörter heraus, die die Zeile nicht selbst nennt, darum
  gilt eine solche Zeile nicht als die des Reglers.

Der Speicher-Schritt der Einrichtung bietet die Länge, für die das Modell trainiert wurde, und
nicht mehr; den Rest bietet die Seite des Modells, sobald es eingerichtet ist.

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

Lässt das Modell Bilder in Anfragen lesen. Ein Bildleser, der auf der Grafikkarte liegt, braucht
zusätzlichen GPU-Speicher; einer, der auf dem Prozessor läuft, nicht. Jedes Modell, das Bilder lesen
kann, hat diesen Schalter, zum Ein- und zum Ausschalten. Die Zeile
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
| „Liest Bilder in Anfragen. Der Bildleser läuft auf dem Prozessor und braucht keinen GPU-Speicher.“ | Bilder sind an, bei einer Engine, deren Bildleser ein Hilfsprogramm auf dem Prozessor ausführt (Edge0). |
| „Aus. Eingeschaltet läuft der Bildleser auf dem Prozessor und braucht keinen GPU-Speicher.“ | Bilder sind aus, die Bildleser-Datei ist schon auf diesem PC, und Edge0 führt sie auf dem Prozessor aus. |
| „Aus. Beim Einschalten wird der Bildleser geladen (…); er läuft auf dem Prozessor und braucht keinen GPU-Speicher.“ | Die Bildleser-Datei ist noch nicht da, und Edge0 führt sie auf dem Prozessor aus, sobald sie da ist. |
| „Nimmt Bilder in Anfragen an. Der Bildleser braucht zusätzlichen GPU-Speicher.“ | Die Größe des Bildlesers ist nicht bekannt, ein oder aus. |
| „Aus. Ob diese Modelldatei einen Bildleser enthält, ist hier nicht bekannt; ohne ihn startet das Modell mit Bildern womöglich nicht.“ | Bei einer Engine, deren Bildleser in der Modelldatei steckt (NInfer und Basalt). |

Der Unterschied liegt bei der Engine: llama.cpp hält den Bildleser auf der Grafikkarte, solange das
Modell läuft; deshalb nennen seine Zeilen den GPU-Speicher, den er braucht.

Edge0 liest Bilder mit einem Hilfsprogramm neben der Engine (dem Bildleser von Strata,
`strata-vision`), das auf dem Prozessor läuft und rund 1 GB Arbeitsspeicher, aber keinen
GPU-Speicher braucht. Die Bildleser-Datei (`mmproj-BF16.gguf`, rund 0,9 GB) gehört zum
veröffentlichten Modellordner. Seine Zeilen sagen das und nennen keinen Wert für GPU-Speicher.

Strata startet den Bildleser mit dem ersten Bild und beendet ihn nach zwei Minuten ohne Bild, er
belegt sonst keinen GPU-Speicher (bei voller Karte liest er auf dem Prozessor). Nur ein
Strata-Modell, das zwei oder mehr Anfragen gleichzeitig verarbeitet (`--batch` oder `--slots` ab
2), hält ihn auf der Karte, und dann nennen die Zeilen den Speicher wieder.

Ein Qwen4- oder Muse-Modell, das für Strata hinzugefügt wird, hat Bilder von Anfang an
eingeschaltet, wenn die Grafikkarte Platz hat: ab 16 GB bei Qwen4; bei Muse muss sie das Modell,
seinen Bildleser und 5 GB mehr fassen. Muse behält seinen Bildleser auf der Karte, solange es läuft.
Eine Datei, die schon auf diesem PC liegt, bekommt Bilder nur dann von selbst, wenn ihr Bildleser
daneben liegt; sonst den Schalter einmal einschalten.

Basalt trägt seinen Bildleser in der Modelldatei und liest ihn dort: Der Schalter nennt keine
Bildleser-Datei, lädt nichts herunter und startet kein Hilfsprogramm. Mit Bildern schreibt er
`--vision dynamic` der Engine. Der Bildleser läuft dann in der Engine auf der Karte des Modells
und belegt im Ruhezustand keinen GPU-Speicher. Eine Zeile kann dort auch eine Karte nennen
(`--vision 1`) oder den Prozessor (`--vision cpu`).

Der Schalter ist eine Änderung wie die anderen: Die Leiste führt „Bilder an“ oder „Bilder aus“ auf
und, wo der Bildleser erst heruntergeladen werden muss, „Bilder an · lädt …“. Ein laufendes Modell
startet dafür neu, und die Leiste sagt das vorher („Übernehmen und neu starten“, „Neustart etwa …
s“, „Gedächtnis wird vorher gesichert“). Während der Bildleser geladen wird, zeigt die Leiste
„Bildleser wird geladen · … von …“ mit einem Fortschrittsbalken; danach folgt der Neustart. Die
Schätzung rechts rechnet einen Bildleser, der auf der Grafikkarte liegt, schon mit; der von Edge0
fügt ihr nichts hinzu.

Lässt sich kein Bildleser finden, sagt die Leiste „Für dieses Modell wurde kein Bildleser gefunden.
Die Projektor-Datei (mmproj-….gguf) wählen.“ und bietet **„Datei wählen…“** an: Die gewählte Datei
wird genutzt und die Änderung noch einmal gesendet.

Weitere Meldungen:

- „Dieser Edge0-Installation fehlt das Bildleser-Programm (strata-vision). Edge0 unter Engines neu
  installieren, dann Bilder einschalten.“ (sie nennt die Engine der Zeile des Modells, Edge0 oder
  Strata; eine Edge0-Installation aus der Zeit, bevor das Bildleser-Programm dazugehörte, braucht
  **„Getestete Version neu installieren“** in ihrem Menü unter [Engines](engines.md), dieselbe
  Version mit dem Programm; vorher wird nichts heruntergeladen)
- „Dieser llama.cpp-Build kann die Bilder dieses Modells noch nicht lesen. Einen neueren Build nehmen
  oder das Modell auf einer anderen Engine hinzufügen.“ (Muse 1.5 Glimmer auf dem getesteten
  llama.cpp: Text geht dort, Bilder gehen auf Strata und Basalt)
- Wenn der Download selbst scheiterte: „Der Bildleser ließ sich nicht laden. Details stehen in den
  Logs.“
- Jeder andere Fehler sagt „Ein Fehler ist aufgetreten. Details stehen in den Logs.“ mit **„Logs
  öffnen“**; ein Abbruch sagt nichts und lässt die Änderung vorgemerkt.
- Ein Bildleser, der erst gefunden werden muss, zeigt „Bildleser wird gesucht …“, bis die Bytes zu
  kommen beginnen.
- Wurden mit dem Schalter andere Änderungen übernommen und scheiterte nur der Schalter, startet das
  Modell trotzdem mit ihnen neu, und die Leiste sagt „Die übrigen Änderungen sind übernommen;
  Bilder wurden nicht umgeschaltet.“ mit dem Grund; die Bilder-Änderung bleibt vorgemerkt und
  lässt sich erneut versuchen.

Zwei Fälle haben keinen Schalter, und die Zeile sagt, warum:

- „Diese Engine liest keine Bilder.“ (PolyStrata: ihr Server weist ein Bild auf allen drei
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
| Basalt | Aus, Kurz, Gründlich | die Stufe (`--reasoning-effort`: `none`, `low`, `medium`, `high`, `xhigh` oder `max`; „Aus“ ist das `none` der Engine, „Gründlich“ ihr `xhigh`) |
| vLLM | Aus, An | die Standard-Schlüsselwörter der Chat-Vorlage (`--default-chat-template-kwargs '{"enable_thinking": …}'`) |
| FreeToken | keine | nichts: „FreeToken hat beim Start keine Einstellung für das Nachdenken. Apps können es in jeder Anfrage verlangen, oder das Modell entscheidet selbst.“ |

Bei den Engines mit Stufen ist „Kurz“ die Stufe `low` und „Gründlich“ die höchste, die die Engine
hat.

vLLM kennt nur An und Aus: Die Seite sagt „Diese Engine kennt das Nachdenken nur als An oder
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
| Jetzt nicht genug frei | Passt auf die leere Karte, aber andere Programme belegen gerade zu viel. Detail unten |
| Größer als die Grafikkarte | Die Engine legt den Rest in den Arbeitsspeicher. Es läuft, langsamer. |
| Passt nicht | … zu viel. |

Detail der Zeilen mit „Detail unten“, je eine pro Zeile:

- Jetzt nicht genug frei: Bei einem Modell, das einen Teil von sich im Arbeitsspeicher hält
  (Strata, PolyStrata, Edge0), sagen dieselben Worte, dass der Arbeitsspeicher knapp ist: „braucht
  … Arbeitsspeicher · jetzt … frei, … müssen frei bleiben · das System kann sonst andere Programme
  beenden“. Der PC hält 4 GiB seines Arbeitsspeichers frei, oder 5 %, wo das mehr ist, und die Zeile
  erscheint, wenn die Programme, die gerade laufen, dem Modell weniger lassen. Bei einem langen
  Gedächtnis, etwa 1M bei Strata, gehört der Zwischenspeicher, den die Engine im Arbeitsspeicher
  festhält, zu dem, was es braucht.

Die Karte folgt dem Regler für das Gedächtnis einen Moment nach dem letzten Tastendruck oder Ziehen,
nicht bei jedem Schritt; bis dahin gelten ihre Zahlen für das Gedächtnis davor, und die Schaltflächen der
Leiste („Übernehmen und neu starten“, „Speichern“) warten darauf.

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

Wechselt ein anderer Client das Modell, während die Seite offen ist oder die App gerade
speichert, gelten die Änderungen beim nächsten Start des bearbeiteten Modells. Das andere
Modell läuft weiter.
Scheitert ein Neustart und lädt der Daemon sein Ersatzmodell, zeigt die Seite, welches Modell
jetzt läuft. Die gespeicherten Einstellungen bleiben im Katalog.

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
nicht hat (etwa `mistral`, das `[TOOL_CALLS]` braucht), unter Angabe des fehlenden Tokens abgelehnt.
Der Llama-JSON-Parser von vLLM 0.34 erkennt auch reines JSON und funktioniert damit auch bei
Tokenizern ohne `<|python_tag|>`.

Unter **Slots** stellst du ein, wie viele Anfragen gleichzeitig laufen können. Wenn die
Engine die Anzahl selbst wählt, kannst du sie mit **Slot-Anzahl festlegen** vorgeben.
Beim Übernehmen der neuen Anzahl wird das vorhandene Rohargument für die Slot-Anzahl
ersetzt. Der angezeigte Kontext ist die Obergrenze pro Anfrage. Bei einem gemeinsamen
Cache nutzen parallele Anfragen den Pool nach Bedarf.
