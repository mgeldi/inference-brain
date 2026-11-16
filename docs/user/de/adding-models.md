# Weitere Modelle und Engines hinzufügen

Auf einem PC können viele Modelle liegen. Eines läuft auf einmal; eine App wechselt, indem sie ein
anderes nennt ([Modelle laufen lassen](running-models.md)).

## Ein Modell, das die App empfiehlt

1. **Modelle** öffnen. Unter der eigenen Liste zeigt „Passend für diesen PC“ die empfohlenen Modelle
   und getesteten Vorschläge für diesen PC.
2. Bei einem empfohlenen Modell **„Einrichten“** drücken: Die App installiert, falls nötig, seine
   Engine, lädt das Modell herunter und startet es, wie beim [ersten Start](first-start.md). Bei
   einem getesteten Vorschlag **„Herunterladen“** drücken.

## Ein Modell von Hugging Face

1. **Modelle** öffnen, **„Modell hinzufügen“** drücken, dann den Reiter **„Hugging Face“**. (In der
   Einrichtung steckt dieselbe Suche hinter „Bei Hugging Face suchen“.)
2. Den Namen eines Modells oder eines Autors eingeben und **„Suchen“** drücken. Gelistet werden nur
   Repositories mit GGUF-Dateien; dieser Weg ist also für Engines, die GGUF lesen (vor allem
   llama.cpp).
3. Ein Ergebnis öffnen. Unter **„Version (Quant)“** hat die App die Version gewählt, die zu diesem PC
   passt („Nach Dateigröße gewählt“). Ein kleinerer Quant ist eine kleinere Datei mit etwas
   schlechteren Antworten; siehe [Glossar](glossary.md#quant). Die Zeile „Warum diese“ erklärt die
   Wahl.
4. Die **Lizenz** prüfen. Ein Modell, dessen Seite keine Lizenz nennt, wird nicht heruntergeladen.
   Ein **„Geschützt“** markiertes Modell braucht das Hugging-Face-Token eines Kontos, das der Autor freigegeben
   hat: „Token hinzufügen“ speichert es in der Windows-Anmeldeinformationsverwaltung.
5. **„Herunterladen“** drücken. Die App verbindet sich mit huggingface.co, lädt die Datei, prüft sie
   gegen die Prüfsumme, die Hugging Face veröffentlicht, legt sie in den Modellordner und nimmt sie
   in die Modelle auf. Das Fenster darf geschlossen werden; der Download läuft weiter.

Ein Repository, das einen Bildleser (eine Projektor-Datei) führt, trägt das Etikett **„Bilder“**, in
den Treffern und wenn es geöffnet ist. Nach dem Download sagt eine Zeile, was aus dem Bildleser
wurde: „Liest Bilder: Der Bildleser wurde mitgeladen.“ (Bilder sind an), „Bilder sind aus: Der
Bildleser passt nicht ohne Weiteres. „Bilder verstehen“ auf der Modellseite schaltet sie ein.“ oder
„Der Bildleser ließ sich nicht laden. Das Modell läuft ohne ihn; „Bilder verstehen“ auf seiner Seite
versucht es erneut.“ Bilder lassen sich später auf der Modellseite einschalten ([Bilder verstehen
(Vision)](model-page.md#bilder-verstehen-vision)).

Ist die gewählte Version größer als die Grafikkarte, warnt die App und fragt nach („Trotzdem
herunterladen“). Das Modell läuft dann nur mit einem Teil im Arbeitsspeicher, langsamer, oder gar
nicht.

Ein Repository, das ein ganzer Modellordner für die Engine Edge0 ist (er enthält `model.json`,
`experts.bin` und zwei GGUF-Dateien unter rund siebzig Dateien), ist kein Satz von Versionen. Sein
Treffer trägt das Etikett **„Edge0-Ordner“** und die Größe des ganzen Ordners („98,1 GB in 68
Dateien“); er hat kein Etikett „Bilder“, keinen Balken und keine Version zum Wählen, und es wird
hier nichts davon heruntergeladen, weil keine einzelne Datei des Ordners ein Modell ist. Die
geöffnete Seite sagt, wie er hinzukommt: **„Einrichten“** bei **„Edge0 145B Q3_K“** unter Modelle,
„Passend für diesen PC“ drücken (der einzige Edge0-Ordner mit einem Einrichtungseintrag) oder einen
Ordner, der schon auf diesem PC liegt, mit **„Modell hinzufügen“**, **„Auf diesem PC“**, „Ordner
wählen“ hinzufügen. Das Urteil neben der Größe ist das des Einrichtungseintrags („Ordner passt auf
diesen PC“ oder „Zu groß für diesen PC“) und „Passform unbekannt“ bei einem Ordner, den kein Eintrag
einrichtet. Hugging Face hält die kleinen Dateien eines solchen Ordners in Git und veröffentlicht
dafür keine Prüfsumme; deshalb lädt diese App keinen Ordner herunter, dessen Dateien sie nicht
prüfen kann.

## Eine Modelldatei, die schon da ist

Für ein Modell, das schon heruntergeladen wurde, etwa mit LM Studio.

1. **Modelle** öffnen, **„Modell hinzufügen“**, Reiter **„Auf diesem PC“**.
2. **Modelldatei oder -ordner**: „Datei wählen“ für eine `.gguf`-Datei, „Ordner wählen“ für ein
   Modell in einem Ordner.
3. **Name**: so erscheint es in den Listen; daraus entsteht der kurze Schlüssel, den Apps nutzen
   können.
4. **Engine**: die Engine, die es ausführt. Angeboten werden nur installierte Engines; sonst zuerst
   unter [Engines](engines.md) eine installieren.
5. **Gedächtnis (Kontext)**: in Tokens. Lässt sich später auf der Seite des Modells ändern.
6. **„Modell hinzufügen“** drücken.

Nichts wird kopiert, verschoben oder gelöscht: Das Modell bleibt, wo es ist. Ist die Datei schon das
Modell einer anderen Karte, sagt die App das und bietet „Diese Karte öffnen“ an. Eine Datei, die nur
wie eine GGUF-Datei heißt, leer oder unvollständig ist, wird mit einem Satz abgelehnt, der den Grund
nennt.

### Welche Engine welche Datei liest

| Engine | Was sich hinzufügen lässt |
| --- | --- |
| llama.cpp | Jede GGUF-Datei (auch in Teile geteilt). Die sichere Wahl für eigene Dateien. |
| PolyStrata | Eine einzelne GGUF-Datei (geteilte Teile erlaubt) eines MoE-Modells; die App bereitet den Tokenizer-Ordner vor, den die Engine braucht. |
| Strata | Eine GGUF-Datei eines Qwen3.8-Flash-Next-Modells (Original, Swift 1.5, Coder, die Dateien von Unsloth; geteilte Teile erlaubt). Strata braucht dazu ein vorbereitetes Pack: Die App schreibt es beim Hinzufügen (Sekunden bei den GSQ-RCO-Dateien, Minuten bei anderen) und wählt die Einstellungen für diesen PC. Andere Modelle, auch Qwen3.6-35B-A3B, lehnt sie mit dem Grund ab; dafür llama.cpp wählen. |
| Edge0 | Den veröffentlichten Edge0-Modellordner, unverändert. Ein Ordner bei Hugging Face wird im Reiter „Hugging Face“ nicht heruntergeladen (siehe oben). |
| NInfer | Eine `.ninfer`-Datei der Formatversion 3. |
| vLLM | Einen Modellordner, wie Hugging Face ihn veröffentlicht: `config.json` und der Tokenizer neben den `.safetensors`-Dateien. |
| FreeToken | Einen Modellordner in dem Format, das FreeToken liest. |

Der Bildschirm „Engines“ zeigt dasselbe je Engine unter „Modelldateien“.

## Weitere Engines

[Engines](engines.md) öffnen, eine Engine mit „Nicht installiert“ anklicken und „Getestete Version
installieren“ drücken. Oder eine vorhandene mit „Vorhandene übernehmen“ übernehmen. Ein Modell
wechselt auf seiner eigenen Seite, in der Karte „Engine“, zu einer anderen Engine.

## Wo die Modelle liegen

| Was | Wo unter Windows |
| --- | --- |
| Heruntergeladene Modelle | `%LOCALAPPDATA%\InferenceBrain\models\<Autor>\<Repository>\<Datei>` |
| Noch nicht fertige Downloads | `%LOCALAPPDATA%\InferenceBrain\staging\` |
| Engines | `%LOCALAPPDATA%\InferenceBrain\` (in eigenen Ordnern) |
| Modelle, die von woanders hinzugefügt wurden | wo sie lagen; die App merkt sich nur den Pfad |

Einstellungen, Allgemein, **„Modellordner“** ändert, wo die App nach Modelldateien sucht. Die Seite
eines Modells zeigt den Pfad seiner Datei in der Karte „Datei“ („Pfad kopieren“).

## Ein Modell entfernen

Im Menü des Modells unter „Modelle“: **„Entfernen…“** nimmt es aus der Liste und behält die Datei,
außer „Modelldatei auch löschen“ ist angehakt; der Dialog sagt dann „Sein Bildleser wird mit gelöscht,
es sei denn, ein anderes Modell nutzt ihn ebenfalls.“, und der Bildleser des Modells geht mit. **„Archivieren…“** löscht die Dateien des Modells,
behält aber die Karte mit Einstellungen und Tempoverlauf, sodass „Erneut herunterladen“ es
zurückholt. Eine Datei außerhalb des Modellordners löscht das Archiv nie, den für die Engine
vorbereiteten Ordner im Modellordner (`.prepared` bei Strata) schon. Der Dialog nennt jede Datei mit
ihrer Größe, jeden Teil einzeln.
