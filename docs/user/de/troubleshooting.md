# Fehlerbehebung

Die meisten Meldungen der App sagen, was passiert ist, und den einen nächsten Schritt. „Details
stehen in den Logs“ heißt: Der vollständige Grund steht in den Logdateien
([unten](#wo-die-logs-liegen)).

## Ein Download oder eine Einrichtung wurde unterbrochen

Nichts geht verloren, wenn die App beendet wird, das Netz abbricht oder eine Engine-Installation
abgebrochen wird:

- **Ein Modell-Download** behält den bisher geladenen Teil. Unter **Modelle** zeigt ein
  „Unterbrochener Download“ **„Fortsetzen“** (macht dort weiter) und **„Verwerfen“** (löscht die
  Teildatei).
- **Eine Einrichtung mit einem Knopf** behält die Dateien, die vollständig ankamen. Unter
  **Modelle**, „Passend für diesen PC“, bei diesem Modell **„Fortsetzen“** drücken.
- **Eine Engine-Installation** behält einen abgebrochenen Download; eine neue Installation macht dort
  weiter. Eine Engine, die auf diesem PC gebaut wird (Edge0 und NInfer unter Linux), behält
  keine Datei, die ganz angekommen ist: Nach einem Abbruch oder Fehler während des Bauens wird der
  Quellcode neu heruntergeladen.
- **„Einrichtung abbrechen“** ist etwas anderes: Es löscht absichtlich, was neu heruntergeladen
  wurde.

Stimmt die Prüfsumme eines Downloads nicht, wird die Datei gelöscht und nichts hinzugefügt. Später
erneut versuchen; meist war die Übertragung beschädigt.

## Ein Modell passt nicht

Wird ein Modell gestartet, das nicht passt, öffnet sich ein Dialog, bevor etwas gestoppt wird: „…
passt gerade nicht ganz“ (andere Programme belegen den nötigen Speicher) oder „… passt nicht auf
diesen PC“. Das laufende Modell läuft weiter. Der Dialog bietet die Auswege an, die hier
funktionieren:

- **„Mit … statt … Gedächtnis starten“**: ein kleineres Gedächtnis (Kontext). Das Modell vergisst
  früher, sonst ändert sich nichts; später lässt es sich wieder erhöhen.
- **„Teil des Modells in den Arbeitsspeicher“**: läuft, aber langsamer.
- **„Erst … bitten, Speicher freizugeben“**: nur, wenn für ein anderes Programm ein Hook eingerichtet
  ist (Einstellungen, Experte, „Hooks vor dem Start“).
- **„Trotzdem starten“**: kann mit „zu wenig Speicher“ abbrechen oder andere Apps von der Karte
  verdrängen.

Dauerhaft hilft: auf der [Seite des Modells](model-page.md) das Gedächtnis (Kontext) senken, bis die
Schätzung „Passt“ sagt, oder eine kleinere Variante (Quant) des Modells wählen. Programme, die die
Grafikkarte stark nutzen (Spiele, Videoschnitt), vor dem Start eines großen Modells schließen.

In der Einrichtung kommt „Die Speicherprüfung hat den Start angehalten. Ein kleineres Gedächtnis
(Kontext) hilft.“ mit dem Knopf „Gedächtnis senken“.

## Der Bildschirm flackert oder ruckelt, während ein Modell läuft

Windows, der Browser und das Modell teilen sich die Grafikkarte. Füllt das Modell die Karte bis zum
letzten Megabyte, bleibt Windows kein Platz zum Zeichnen, und das Bild kann flackern, ruckeln oder
kurz schwarz werden.

Die Einrichtung lässt darum eine **Reserve** an Grafikspeicher für Bildschirm und Browser frei: bei
den Strata-Modellen, die sie einrichtet, mindestens rund 2,7 GB (auf jeder Karte, bei sehr großen
Karten ein Zwölftel), bei Edge0 4 GB. Was hilft:

1. **Das Gedächtnis (Kontext) des Modells** auf seiner Seite senken. Das gibt bei jeder Engine
   Grafikspeicher frei.
2. **Programme schließen, die die Grafikkarte nutzen**, etwa Spiele oder Videoplayer, solange ein
   großes Modell läuft.
3. **Bei einem Strata-Modell** zeigt „Modelle“ unter Umständen „Reserve für Bildschirm und Browser: …
   MiB angegeben, die Einrichtung nimmt … MiB.“ Dann lässt das Modell weniger frei, als die
   Einrichtung es täte. Auf der Seite des Modells unter „Experte“, „Rohargumente“ anheben: Der Wert
   nach `--vram-reserve-mib` ist die Reserve in MiB. Mindestens den Wert aus der Meldung nehmen. Eine
   größere Reserve lässt weniger Platz für das Gedächtnis des Modells.

## Port 8081 ist belegt

„Port 8081 ist schon von einem anderen Programm auf diesem PC belegt.“ heißt: Ein anderes Programm
hat die Adresse belegt, auf der Inference Brain antwortet. Entweder das Programm beenden oder einen
anderen Port wählen: die Einstellungen auf „Experte“ stellen, „Gateway“ öffnen, „Port“ ändern. Danach
den Apps die neue Adresse geben (Start zeigt sie).

## Der Hintergrunddienst antwortet nicht

Der Hinweis „Der Hintergrunddienst (Daemon) antwortet nicht“ heißt: Der Teil von Inference Brain, der
die Modelle betreibt, reagiert nicht. **„Erneut versuchen“** drücken. Bleibt es so, „Logs öffnen“ und
in `daemon-start.log` (warum er nicht startete) und `daemon-last-words.txt` (warum er nach dem Laufen
endete) nachsehen.

„Another Inference Brain owns the daemon“ beim Start heißt: Eine frühere Instanz läuft noch. Sie über
ihr Symbol im Infobereich beenden oder im Task-Manager beenden, dann neu starten.

Beim Anmelden an Windows kann der Infobereich noch beschäftigt sein. Dann meldet Inference Brain
„Inference Brain läuft ohne Tray-Symbol“ und startet trotzdem: Das Fenster öffnet sich, das Symbol
wird im Hintergrund erneut angefragt, und bis es da ist, minimiert Schließen das Fenster, statt es
zu verstecken. Nichts ist zu tun.

## Eine Karte zeigt „Startet so nicht“

Unter „Modelle“ sagt eine Karte, warum ihre Engine sie so nicht starten kann, und bietet keinen Start
an, sondern die Wege, die helfen; der Satz nennt genau die Knöpfe, die daneben stehen. Dasselbe steht
auf der Seite des Modells und auf „Start“, wenn es das Standardmodell ist, in jedem Zustand (auch wenn
es zuletzt gestoppt wurde), dort ohne „Entfernen …“; die Einrichtung bietet eine solche Karte nicht
zur Auswahl an:

- „Startet so nicht: Strata braucht das Modell vorbereitet. …“: eine Strata-Karte ohne ihr Pack,
  etwa aus einer älteren Version. **„Einrichtung abschließen“** auf der Karte bereitet es vor (bei
  den GSQ-RCO-Dateien einige Sekunden); danach startet sie.
- „Startet nicht: Strata unterstützt native Qwen4-Pakete, Inkling 2 Mini und Qwen3.8-Flash-Next-Modelle; diese Datei ist ein anderes Modell
  (…)“: Strata kann die Datei gar nicht ausführen (etwa eine gpt-oss-Datei, die eine ältere Version
  zuließ). **„Mit llama.cpp hinzufügen“** macht sie zu einem Modell von llama.cpp, oder
  **„Entfernen …“** nimmt die Karte weg. Ist llama.cpp noch nicht installiert, steht dort
  **„llama.cpp einrichten“**: es öffnet „Engines“; danach bietet die Karte „Mit llama.cpp hinzufügen“.
- „Startet so nicht: Im Modellordner für Edge0 fehlt experts.bin. …“: dem Ordner fehlt die genannte
  Datei (bei vLLM `config.json` oder die Gewichte). **„Edge0 145B Q3_K einrichten“**
  lädt das veröffentlichte Modell mit einem Knopf (nur solange es auf diesem PC noch nicht
  eingerichtet ist), **„Anderen Ordner wählen …“** nimmt einen
  vollständigen Ordner, **„Entfernen …“** nimmt die Karte weg.
- „Die Modelldatei ist beschädigt oder kein Modell“: die Datei erneut herunterladen oder kopieren.

Ist das Standardmodell eine solche Karte, lädt eine Anfrage einer App, die kein Modell nennt, das
Ausweichmodell, solange das Standardmodell nicht starten kann.

## Ein Modell ist gestoppt oder nicht gestartet

„Das Modell hat sich unerwartet beendet und bleibt aus.“ oder „Das Modell ist nicht gestartet.“ auf
„Start“: **„Warum?“** zeigt den Grund der Engine, oder „Logs öffnen“. Häufige Ursachen: Die Engine
fehlt (unter „Engines“ installieren), die Modelldatei wurde verschoben (im Menü der Karte neu
wählen), oder der Grafikkarte ging der Speicher aus (siehe
[ein Modell passt nicht](#ein-modell-passt-nicht)).

„… passte nicht auf die Grafikkarte“: Die Engine hat ausgerechnet, dass das Gedächtnis (Kontext) neben
dem Modell keinen Platz hat, und die Meldung nennt, wie viel fehlte. Auch andere Programme nutzen die
Karte; ein langes Gedächtnis, das gestern passte, kann heute zu lang sein. **„Warum?“** bietet ein
kleineres an: „Mit … starten“ speichert es für dieses Modell und startet es. Die Größe ist geschätzt;
reicht sie nicht, nennt die neue Meldung neue Zahlen.

## Der Test auf „Start“ schlägt fehl

- „Das Modell hat das Testlimit von 128 Tokens ohne sichtbare Antwort erreicht“: Das Modell hat den
  Test mit Nachdenken verbracht. Auf seiner Seite „Nachdenken“ auf „Aus“ oder „Kurz“ stellen und neu
  testen. Apps sind nicht auf 128 Tokens begrenzt.
- „Der Hintergrunddienst hat den Schlüssel dieses Tests nicht angenommen“: den Hintergrunddienst neu
  starten. Nach einem neuen Schlüssel bietet Einstellungen, „Verbindung“, „Jetzt neu starten“ an;
  sonst Inference Brain über das Symbol im Infobereich beenden und wieder öffnen.
- „Der Schlüssel für Apps wurde im Schlüsselbund des Systems nicht gefunden“: ein Neustart des
  Hintergrunddienstes auf dieselbe Weise erzeugt einen neuen; ihn den Apps geben.

## Eine App wird abgewiesen

„Eine App wurde abgewiesen: kein gültiger Schlüssel“ unter „Zuletzt“: Der Schlüssel der App ist
falsch oder alt. Den Schlüssel auf „Start“ neu kopieren und in der App eintragen. Nach „Neu
erzeugen …“ braucht jede App den neuen Schlüssel.

## Eine App schickt ein Bild und bekommt einen Fehler

Die App zeigt diesen (englischen) Satz oder eine kürzere Meldung, die ihn enthält:

> … runs with images off, so it cannot read the image in this request. Switch on "Understand
> images (Vision)" on the model's page in Inference Brain, or send the request without the image.

Der Name am Anfang ist das Modell, für das das Bild gedacht war. Es läuft ohne seinen Bildleser;
Inference Brain hat die Anfrage deshalb abgewiesen, bevor etwas anderes geschah: Nichts wurde an das
Modell geschickt, und kein anderes Modell wurde gestartet. „Aktivität“ listet die Abweisung auf. Damit
das Modell Bilder lesen kann:

1. Die [Seite des Modells](model-page.md) öffnen (Modelle, dann das Modell) und **„Bilder verstehen
   (Vision)“** einschalten.
2. **„Übernehmen und neu starten“** drücken (**„Speichern“**, wenn das Modell nicht läuft). Der
   Bildleser braucht zusätzlichen GPU-Speicher; die Seite sagt, wie viel.
3. Das Bild erneut senden.

Oder die Anfrage ohne das Bild senden.

Lautet der Satz „… does not read images. Send the request without the image, or use a model whose
entry in GET /v1/models says "vision": true.“, kann das Modell oder seine Engine keine Bilder lesen,
und es gibt dafür keinen Schalter. Ein Modell wählen, das es kann: „Modelle“ kennzeichnet Modelle, die
Bilder lesen, mit „Bilder“, und eine App, die die Modellliste liest, findet bei ihnen `"vision": true`.

## Eine Engine lässt sich nicht installieren

Die Meldung nennt Ursache und nächsten Schritt, zum Beispiel:

- „Der Download wurde unterbrochen. Die Internetverbindung prüfen und es erneut versuchen; er setzt
  dort fort, wo er aufgehört hat.“
- „Nicht genug Speicherplatz. Platz schaffen und es erneut versuchen.“
- „Der NVIDIA-Treiber … ist zu alt für Strata; nötig ist … oder neuer. Den Treiber aktualisieren und
  es erneut versuchen.“
- „Gerade läuft ein Modell mit dieser Engine. Das Modell stoppen und dann erneut installieren.“

Unter Linux werden Edge0 und NInfer auf diesem PC gebaut ([so funktioniert das](engines.md#engines-die-auf-diesem-pc-gebaut-werden-linux)).
Die ersten vier Meldungen unten kommen, bevor etwas heruntergeladen wird, und nennen, was zu beheben
ist; die App installiert weder Compiler noch CUDA Toolkit, also mit der Paketverwaltung des Systems
beheben und „Installieren“ erneut drücken:

- „Zum Bauen dieser Engine fehlen auf diesem PC Werkzeuge: nvcc, ninja. Über die Paketverwaltung des
  Systems installieren und es erneut versuchen.“ Die Namen sind Programme: `nvcc` gehört zum CUDA
  Toolkit, `cmake` ist CMake, `ninja` ist Ninja, `g++` oder `c++` ist der C++-Compiler und
  `pkg-config` ist `pkg-config`.
  - `nvcc` wird auch in `$CUDA_HOME/bin`, `$CUDA_PATH/bin` und unter `/usr/local` und `/opt`
    gesucht (`cuda`, `cuda-13.4`), weil im `PATH` des Hintergrunddienstes oft `/opt/cuda/bin` fehlt.
- „CMake 3.22.1 ist zu alt, um diese Engine zu bauen. Nötig ist Version 3.24 oder neuer. Aktualisieren
  und es erneut versuchen.“ Das Werkzeug und seine Version stehen in der Meldung; Edge0
  braucht CMake 3.24, NInfer 3.28 und ein CUDA Toolkit 13.1.
- „Der CUDA-Compiler nvcc 13.2.51 auf diesem PC erzeugt für Karten der RTX-50-Serie fehlerhaften Code.
  Das CUDA Toolkit auf eine Version aktualisieren, deren nvcc 13.2.86 oder neuer ist, und es erneut
  versuchen.“ Die Zahl hinter „nvcc“ ist die Build-Nummer des Compilers (`nvcc --version` zeigt sie hinter
  dem `V`), nicht die Version des Toolkits. CUDA 13.2.0 und 13.2.1 (nvcc 13.2.51) liefern auf der
  RTX-50-Serie falsche Antworten; CUDA 13.2.2 (nvcc 13.2.86) und ein Toolkit außerhalb der Linie 13.2 sind
  in Ordnung.
- „Der Installationsplan passt nicht mehr zu diesem PC. Die Engine-Liste neu öffnen und die Installation
  von dort aus starten.“ Der Plan für eine Engine, die auf diesem PC gebaut wird, entsteht aus den
  Karten des PCs, wenn die Liste geöffnet wird, und eine Installation führt nur diesen Plan aus. Die
  Meldung erscheint, wenn sich die Karten dazwischen geändert haben oder ein anderes Programm als das
  Fenster eine eigene Installation angefordert hat.
- „Zum Bauen dieser Engine fehlen auf diesem PC Entwicklungsbibliotheken: hwloc, liburing. Über die
  Paketverwaltung des Systems installieren und es erneut versuchen.“ Nur bei NInfer. Die
  Entwicklungspakete (oft `-dev` oder `-devel` im Namen) der genannten Bibliotheken installieren.
- „Das Bauen der Engine ist fehlgeschlagen. Details stehen in den Logs.“ Der Compiler lief und hat
  angehalten. Das Log des Auftrags (`jobs/<Name>.log` im Log-Ordner, „Logs öffnen“) enthält die
  eigene Ausgabe des Compilers; die letzten Zeilen nennen den Grund. Lässt er sich nicht erkennen,
  ein [Diagnosepaket erstellen](#ein-diagnosepaket-erstellen).
- „Die Installation hat zu lange gedauert und wurde gestoppt. Es erneut versuchen.“ Ein Schritt des
  Baus hat sein Zeitlimit überschritten, das ein Mehrfaches dessen ist, was der 16-Thread-PC des
  Projekts braucht; ein PC, der gerade ein Modell bedient oder wenige Kerne hat, braucht vielleicht
  einen zweiten Versuch.

## „Auslagerungsdatei zu klein.“

Windows darf die Auslagerungsdatei für ein großes Modell unter Umständen nicht weit genug
vergrößern. In Windows unter System, Info, „Erweiterte Systemeinstellungen“, Leistung
„Einstellungen“, „Erweitert“, „Virtueller Arbeitsspeicher“, „Ändern“ den Haken „Auslagerungsdateigröße
für alle Laufwerke automatisch verwalten“ setzen. Oder ein kleineres Modell wählen.

## Wo die Logs liegen

Unter Windows: `%LOCALAPPDATA%\InferenceBrain\logs`. Den Ordner öffnen über:

- das Menü oben links in der Seitenleiste, „Logs öffnen“;
- das Symbol im Infobereich, „Logs öffnen“;
- Aktivität, „Logs“, „Logs öffnen“.

Die wichtigsten Dateien:

| Datei | Inhalt |
| --- | --- |
| `desktop.log` | Was Fenster und Symbol im Infobereich getan haben und welche Fehler auftraten. |
| `daemon-start.log` | Warum der Hintergrunddienst nicht gestartet ist. |
| `daemon-last-words.txt` | Warum der Hintergrunddienst nach dem Laufen endete. |
| `jobs\<Name>.log` | Was eine Engine-Installation geschrieben hat. |

Die Zeilen des Hintergrunddienstes selbst, auch die Ausgabe der Engines, stehen außerdem unter
Aktivität, „Logs“. Logs können den Text der eigenen Anfragen enthalten: privat halten.

## Ein Diagnosepaket erstellen

Für eine Fehlermeldung eine ZIP-Datei mit allem, was hilft:

1. Einstellungen, „Diagnose“, „Diagnosepaket“.
2. „Logs einschließen“ anhaken, wenn das Problem in den Logs steht (meist ja). „Anfrageverlauf
   einschließen“ nur anhaken, wenn der Empfänger sehen darf, welche Aufrufe Apps gemacht haben.
3. **„Paket erstellen …“** drücken und einen Ordner wählen. Die Zeile „Gespeichert unter“ zeigt, wo
   die Datei liegt, mit „Pfad kopieren“.
4. Das Paket vor dem Weitergeben durchsehen: Bekannte Geheimnisse sind entfernt, ein Log kann aber
   Text enthalten, den die Bereinigung nicht kennt.

Das Paket wird nie hochgeladen. Es so weitergeben, wie darum gebeten wurde (etwa als Anhang an ein
Issue auf der Projektseite).
