# Weitere Modelle und Engines hinzufügen

Auf einem PC können viele Modelle liegen. Eines läuft auf einmal; eine App wechselt, indem sie ein
anderes nennt ([Modelle laufen lassen](running-models.md)).

Unter **Modelle → Nach Engine durchsuchen** wählst du eine Engine und öffnest ihren Modellkatalog.

## Nach Engine auswählen

Weißt du bereits, welche Engine du verwenden möchtest, öffne **Engines** und wähle bei ihr **„Modelle“**. Dort findest du die veröffentlichten Modelle und Quantisierungen sowie deine bereits hinzugefügten Karten für genau diese Engine. Siehe [Modelle einer Engine](engines.md#modelle-einer-engine).

## Ein Modell, das die App empfiehlt

1. **Modelle** öffnen. Unter der eigenen Liste zeigt „Passend für diesen PC“ die empfohlenen Modelle
   und getesteten Vorschläge für diesen PC.
2. Bei einem empfohlenen Modell **„Einrichten“** drücken: Die App installiert, falls nötig, seine
   Engine, lädt das Modell herunter und startet es, wie beim [ersten Start](first-start.md). Bei
   einem getesteten Vorschlag **„Herunterladen“** drücken.

## Ein Modell von Hugging Face

1. **Modelle** öffnen und **„Modell hinzufügen“** drücken. Ein Fenster enthält alles: die Modelle, die
   die App kennt, Hugging Face und eigene Dateien. (In der Einrichtung steckt dieselbe Suche hinter
   „Bei Hugging Face suchen“.)
2. Die Liste zeigt jedes Modell einmal, mit den Engines, die es auf diesem PC ausführen, ob es passt
   und wie groß es ist. „Sofort nutzbar“ steht zuerst, dann „Engine-Update nötig“ und „Engine noch
   nicht installiert“. Modelle, die nur mit Engines laufen, die dieser PC nicht nutzen kann, fehlen;
   eine Zeile unter der Liste nennt ihre Zahl. Basalt zum Beispiel braucht eine NVIDIA-Blackwell-Karte.
   - Tippen filtert die Liste nach Modell, Ausgabe, Quant oder Engine. „Engine“ und **„Nur was
     passt“** grenzen weiter ein. Beim Tippen wird nichts gesendet.
   - Die Eingabetaste oder **„Hugging Face durchsuchen“** sucht auch dort: Die Treffer stehen unter der
     Liste. Die Suche findet Dateien für GGUF, Strata, Basalt und NInfer, die gefragtesten zuerst.
   - Ein genaues `Besitzer/Repository` oder ein Link zu huggingface.co öffnet das Modell direkt.
   Klicke ein Modell an und wähle **Ausgabe** (die Originalfassung oder etwa eine unzensierte),
   **Engine** und **Version**. Eine Engine, die hier nicht läuft, ist ausgegraut, mit dem Grund dazu.
3. Prüfe die gewählte Datei und ihre Downloadgröße. Bei einer allgemeinen GGUF-Suche schlägt die App
   einen Quant anhand der Dateigröße vor. Bei einem gelisteten Modell ist die größte
   Version vorausgewählt, die passt. Brauchst du dafür eine neuere Engine, zeigt die App die Version an.
   Öffne **Engines**, um sie vor dem Modelldownload zu aktualisieren.
   Auch die Suche nach einem Repository erkennt gelistete Basalt-Packs. „Im Katalog als kompatibel mit Basalt ab 0.6.0 geführt“ nennt beispielsweise die Engine-Version für die gewählte Datei.
   Lesen mehrere installierte Engines die Datei, steht unter den Versionen bei **„Engine“**, welche das
   Modell ausführt. Für eine GGUF-Datei ist llama.cpp vorgewählt; dort lässt sich zum Beispiel Strata
   wählen, wenn ein Strata-Update das Modell gerade erst gebracht hat.
4. Die **Lizenz** prüfen. Ein Modell, dessen Seite keine Lizenz nennt, wird nicht heruntergeladen.
   Ein **„Geschützt“** markiertes Modell braucht das Hugging-Face-Token eines Kontos, das der Autor freigegeben
   hat: „Token hinzufügen“ speichert es in der Windows-Anmeldeinformationsverwaltung.
5. **„Herunterladen“** drücken. Die App verbindet sich mit huggingface.co, lädt die Datei, prüft sie
   gegen die Prüfsumme, die Hugging Face veröffentlicht, legt sie in den Modellordner und nimmt sie
   in die Modelle auf. Das Fenster darf geschlossen werden; der Download läuft weiter.

Lehnt die Engine die fertige Datei ab, zeigt das Fenster ihren Grund und behält die Datei. **„Mit … hinzufügen“**
gibt sie ohne zweiten Download an eine andere installierte Engine, die sie liest. Strata zum Beispiel führt
Mistral 5 Nano Preview nur aus seinen eigenen `.strata`-Paketen aus; GGUF-Dateien davon laufen mit llama.cpp.

Bei einer geprüften Community-Version vergleicht der Katalog die veröffentlichte SHA-256-Prüfsumme jeder Gewichtsdatei mit der für die gewählte Engine geprüften Version. Ersetzt der Herausgeber eine Teildatei, weist das Fenster auf die Änderung hin. Beim Herunterladen prüft die App den Inhalt jeder Teildatei, auch wenn sie bereits im Downloadordner liegt.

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

### Ein ganzer Modellordner (Edge0)

Ein Repository, das ein ganzer Modellordner für die Engine Edge0 ist (er enthält `model.json`,
`experts.bin` und zwei GGUF-Dateien unter vielen weiteren Dateien), ist kein Satz von Versionen.
Sein Treffer trägt das Etikett **„Edge0-Ordner“** und die Größe des ganzen Ordners („105 GB in 20
Dateien“); er hat keinen Balken und keine Version zum Wählen.

Der Ordner enthält den Bildleser des Modells (`mmproj-BF16.gguf`), darum tragen der Treffer und die geöffnete Seite das Etikett **„Bilder“**, wie
bei jedem anderen Modell, das Bilder liest.

Das Urteil neben der Größe ist „Ordner passt auf diesen PC“ oder „Zu groß für diesen PC“, wo ein
Einrichtungseintrag der App den Speicherbedarf genau dieses Ordners nennt (eine Messung), und
**„Passt voraussichtlich auf diesen PC“** oder **„Passt voraussichtlich nicht auf diesen PC“** bei
jedem anderen Ordner. Die App hat es aus den Dateigrößen des Ordners nach der Regel der
Speicherprüfung beim Start berechnet, mit dem eigenen Speicherbedarf der Engine, wie er für das
mitgelieferte Modell gemessen wurde (Kontext 131.072 Token); auf diesem PC ist es nicht gemessen.
„Passform unbekannt“ bleibt für einen PC, dessen Speicher die App nicht lesen kann.

Die geöffnete Seite hat **einen Knopf**, **„Herunterladen und einrichten (105 GB)“**, und sagt
darüber, was er tut:

- woher der Ordner kommt („Von huggingface.co/Edge0/Edge0-145B-NVFP4.“), die Größe in Dateien und
  die Passform;
- die Engine: „Edge0 ist installiert.“; sonst, wie sie auf diesen PC kommt:
  - „Edge0 ist noch nicht installiert und wird zuerst eingerichtet (unter Linux aus dem
    Quelltext gebaut, einige Minuten).“, wo die App sie aus festem Quelltext baut (Linux),
  - „Edge0 ist noch nicht installiert und wird zuerst eingerichtet (30,0 MB werden
    heruntergeladen).“, wo sie ein geprüftes Archiv herunterlädt (Windows),
  - und nur „Edge0 ist noch nicht installiert und wird zuerst eingerichtet.“ für den Moment,
    bevor die App ihren Installationsplan gelesen hat;
- wie jede Datei geprüft wird: „Jede Datei wird gegen die Angaben von Hugging Face geprüft (Commit
  cf4c3d9).“
  - Eine Datei, die Hugging Face in LFS hält, wird gegen die SHA-256 geprüft, die Hugging Face
    veröffentlicht.
  - Eine kleine Datei, die dort in Git liegt, hat dort keine SHA-256: Die App holt ihre Bytes an
    diesem Commit, prüft Länge und die Git-Objekt-ID, die Hugging Face für die Datei auflistet,
    und prüft den Download gegen die SHA-256 genau dieser Bytes.
  - Eine Git-Objekt-ID schützt vor einer beschädigten oder geänderten Übertragung; wer die Datei
    gemacht hat, sagt sie nicht, und die SHA-256 von Hugging Face sagt es ebenso wenig.
  - Jede Datei wird geprüft, bevor das Modell zu Ihren Modellen hinzugefügt wird: Auch eine Datei,
    die unter dem richtigen Namen und in der richtigen Größe schon im Modellordner liegt, wird
    ganz gelesen und muss übereinstimmen; sonst hält die Einrichtung an und lässt die Datei
    unberührt.
  - Das hinzugefügte Modell hält den Ordner und das Repository fest, aus dem es stammt, nicht die
    Prüfsummen; das Protokoll der Einrichtung nennt den Commit und sagt, wie viele Dateien geprüft
    wurden;
- was der Knopf tut: „Lädt die 20 Dateien des Ordners in Ihren Modellordner, prüft jede einzelne,
  richtet die Engine Edge0 ein, falls sie fehlt, fügt das Modell hinzu und startet es.“

Dateien, die schon ganz im Modellordner liegen, werden nicht erneut heruntergeladen („… davon
liegen schon im Modellordner und werden nicht erneut heruntergeladen.“); die Größe auf dem Knopf
ist, was noch herunterzuladen ist (auch was ein unterbrochener Download unfertig hinterlassen hat,
wird nicht erneut geholt), und liegen alle Dateien schon da, heißt der Knopf **„Einrichten“**. Die
Platzprüfung rechnet diese Größe plus 1 GiB Reserve, genau wie die Einrichtung beim Druck; ein
unterbrochener Download lässt sich daher immer fortsetzen, wenn der Datenträger Platz für den Rest
hat. Hält die App den Ordner für voraussichtlich zu groß für diesen PC, wartet der
Knopf auf das Kästchen **„Trotzdem herunterladen“**.

Der Knopf ist aus, mit dem Grund darüber, wenn:

- die Modellseite keine Lizenz nennt;
- Hugging Face für das Repository keinen Commit nennt („Hugging Face nennt für dieses Repository
  keinen Commit, daher lassen sich die Dateien nicht prüfen.“);
- im Ordner eine Datei fehlt, die Edge0 braucht („Im Ordner fehlt …; Edge0 braucht diese Datei.“);
- Edge0 auf diesem PC nicht läuft;
- auf dem Modell-Datenträger weniger Platz ist, als der Download braucht („Nicht genug
  Speicherplatz: … sind noch herunterzuladen, … sind frei.“);
- oder eine andere Einrichtung läuft.

Nach dem Druck zeigt die Seite dieselbe Fortschrittskarte wie der erste Start: „Dateiliste des
Ordners wird gelesen …“. Dann die drei Zeilen **Engine** (unter Linux „Engine wird auf diesem PC
gebaut“, einige Minuten; unter Windows der Download der Engine), **Modell** („Wird heruntergeladen · 26,3 von 105 GB · 25 %“ über alle
Dateien des Ordners, dann das Prüfen und „Modell wird hinzugefügt“) und **Start**.

**„Download abbrechen“** hält ihn an. Was das hinterlässt, hängt davon ab, wo die Einrichtung stand: Solange
die Dateiliste des Ordners gelesen oder die Engine eingerichtet wird, war vom Modell noch nichts
heruntergeladen; kommt gerade eine Datei herunter, wird diese Datei gelöscht. Die fertigen Dateien
bleiben im Modellordner, und ein neuer Druck macht dort weiter.

Am Ende steht „Edge0-145B-NVFP4
ist zu den Modellen hinzugefügt.“ wie bei einer einzelnen Datei; **„Fertig“** öffnet die Seite des
Modells ([Modellseite](model-page.md)) mit Start und Laden, „Zurück zu den Treffern“ führt zur
Liste.

Läuft ein anderes Modell, sagt die Zeile Start „Nicht gestartet: Ein anderes Modell läuft“.
Scheitert die Einrichtung erst nach dem Hinzufügen des Modells (beim Start), steht dort „Das Modell
wurde hinzugefügt, aber nicht gestartet“.

Den Bereich zu schließen hält die Einrichtung nicht an;
öffnet man „Modell hinzufügen“ wieder, zeigt das Fenster die laufende Einrichtung mit ihrem Fortschritt
und dem Abbrechen, auch solange sie nur die Dateiliste des Ordners liest. Läuft die Einrichtung
eines anderen Ordners, sagt diese Seite „Eine andere Einrichtung läuft.“

Ist etwas nicht in Ordnung, sagt die App es, bevor etwas heruntergeladen wird, unter „Der Ordner
wurde nicht eingerichtet“:

- „Das Repository hat sich auf Hugging Face geändert, seit es aufgelistet wurde. Suchen Sie erneut
  und starten Sie den Download dann noch einmal.“
- „Edge0 kann in der Version, die diese App einrichtet, dieses Modell nicht ausführen (…). Es wurde
  nichts heruntergeladen.“ (maßgeblich ist die Modellliste der Edge0-Version, die die App
  installiert, nicht die einer womöglich schon installierten)
- „… lässt sich nicht schreiben: …“ für einen Dateinamen, den die App nicht als Datei schreiben
  kann, und (unter Windows) „Eine Datei des Ordners hätte einen Pfad von … Zeichen, und Windows
  öffnet höchstens …“: den Modellordner weiter oben im Dateisystem ablegen und dann erneut starten.
- „… lässt sich nicht prüfen: Hugging Face veröffentlicht dafür keine SHA-256-Prüfsumme. Es wurde
  nichts heruntergeladen.“
- „… ist nicht so angekommen, wie Hugging Face die Datei auflistet. Es wurde nichts geschrieben.
  Ursache kann ein beschädigter Download oder eine geänderte Datei sein; versuchen Sie es später
  erneut.“
- „Nicht genug Speicherplatz: … sind noch herunterzuladen, … sind frei.“

Ein Ordner, der schon auf diesem PC liegt, wird ohne Download mit **„Modell hinzufügen“**, **„Datei
auf diesem PC“**, „Ordner wählen“ hinzugefügt.

## Eine Modelldatei, die schon da ist

Für ein Modell, das schon heruntergeladen wurde, etwa mit LM Studio.

1. **Modelle** öffnen, **„Modell hinzufügen“**, dann **„Datei auf diesem PC“**. Ein Pfad im Suchfeld
   und die Eingabetaste öffnen dasselbe Formular.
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
| llama.cpp | Jede GGUF-Datei (auch in Teile geteilt). Die sichere Wahl für eigene Dateien. Die aktuelle Version liest auch die MXFP4- und Q2_K-GGUF-Dateien von Mistral 5 Nano Preview sowie Muse 1.5 Glimmer; mit dem passenden Bildleser verarbeiten sie auch Bilder. |
| PolyStrata | Eine GGUF-Datei für die Engine strata-poly. Die App extrahiert den Tokenizer beim Hinzufügen einer lokalen Datei und nach einem geprüften Hub-Download. Die Version 0.2.20-poly.17 unterstützt Textchat mit Inkling 2 Mini (Unsloth UD-Q4_K_XL) und Groot 19B-A3B 261023 (Bartowski Q4_K_M). |
| Strata | Wähle Qwen4 im Strata-Engine-Katalog. Dort lädt die App das Paket zusammen mit Nachschlagetabelle, Tokenizer und Entwurfsmodell herunter. Detail unten |
| Edge0 | Den veröffentlichten Edge0-Modellordner, unverändert. „Modell hinzufügen“ lädt einen solchen Ordner herunter und richtet ihn ein (siehe oben). |
| Basalt | Eine `.basalt`-Datei. Detail unten |
| NInfer | Eine `.ninfer`-Datei der Formatversion 3. Der Linux-Build für die RTX 5090 unterstützt jetzt Inkling-2-Mini. Die Datei heißt `neroued/Inkling-2-Mini-NInfer/inkling2_mini.ninfer`. Der Linux-Build für die RTX 5090 liest auch kompatible Qwen4-Konvertierungen und Fine-Tunes im v3-Format. Wähle die lokale `.ninfer`-Datei. DFlash2 und Bildeingaben erfordern die entsprechenden Komponenten in dieser Datei. |
| vLLM | Einen Hugging-Face-Modellordner mit Konfiguration, Tokenizer und Gewichten. vLLM 0.34 unterstützt unter anderem die neuen Chatmodelle Ripple-65B Preview, MiniMax-M3.1-Flash, Mistral Large 4 und ZAYA1. Die Hardwareanforderungen hängen vom Modell ab. |
| FreeToken | Einen FTW- oder Hugging-Face-Modellordner oder eine unterstützte GGUF-Datei. Im Assistenten lassen sich Dateien und Ordner auswählen. Gemma 4 E2B und E4B unterstützen mit 0.2.3 Texteingaben. Für DeepSeek V4.1 Flash, Flint und Ripple-65B Preview gibt es ebenfalls GGUF-Unterstützung. Bei DeepSeek V4.1 Flash müssen die Engram-Gewichte zur selben GGUF-Datei oder ihrer Teilserie gehören. FreeToken 0.2.5 lädt keine separate Engram-Datei. |

Detail der Zeilen mit „Detail unten“, je eine pro Zeile:

- Strata: Ein Modell, das hier nicht steht, übergibt die App der Einrichtung der installierten
  Strata-Version; sie bereitet jedes Modell vor, das diese Version unterstützt. Die App bereitet GGUF-Dateien für Qwen3.8 Flash Next als Pakete vor. GGUF-Dateien von Muse
  1.5 Glimmer laufen unverändert, auch bearbeitete. Für Qwen4-35B-A3B eignen sich zweiteilige
  GGUF-Dateien und .strata-Pakete in Compact, Balanced oder Ultra; auch v3- und abliterierte Pakete
  laufen, wenn die Nachschlagetabelle und der Ordner `tokenizer` des Originals daneben liegen. Für
  Inkling 2 Mini eignen sich die veröffentlichten .strata-Pakete SQ-10, SQ-15 und SQv2-20 sowie GGUF-Dateien in
  GSQ-RCO IQ3_S oder Unsloth UD-Q4_K_XL. Beim ersten Hinzufügen eines Inkling-Modells lädt die
  verwaltete Strata-Installation die passende Engine (je nach System und CUDA-Version 444–663 MB)
  und Tokenizer-Daten (26 MB). Der Textchat läuft ohne Entwurfsmodell. Stratas eigenes Setup
  unterstützt auch die separate Bilddatei und den optionalen DFlash-2-Drafter.
- Basalt: Das offizielle Inkling-2-Mini-MX8-Pack läuft ab Basalt 0.5.6. Das Uncensored-MX8-Pack von
  ykarout braucht für seinen eingebetteten DFlash2-Drafter mindestens 0.6.0. Ab Basalt 0.6.1 ist
  auch das offizielle NVFP4-Pack für Qwen3.6-35B-A3B verfügbar. Ab Basalt 0.7.1 ist auch das
  offizielle NVFP4-Pack für Qwen4-35B-A3B verfügbar; es verarbeitet Bilder und braucht rund 21 GiB
  auf der Grafikkarte. Basalt 0.9.0 ergänzt das offizielle MXFP4-Pack von Mistral 5 Nano Preview
  (`Mistral-5-Nano-Preview-MXFP4.basalt`), das seinen MTP-Drafter und Bilderleser enthält; es braucht
  eine 32-GB-Blackwell-Karte und Arbeitsspeicher etwa in Größe der 55,15 GiB großen Datei. Basalt 0.6
  liest auch Gemma 4 IT in den Größen 12B, 26B A4B und 31B sowie ERNIE 5.5 Flash Preview. Die Packs
  für 26B A4B und 31B verarbeiten auch Bilder. Die 12B- und ERNIE-Packs verarbeiten nur Text. Der
  ERNIE-Download ist rund 167 GB groß. Für eine Grafikkarte mit 16 bis 32 GB empfiehlt der Anbieter
  192 GB Arbeitsspeicher.

Wenn vLLM ab Version 0.34 installiert ist, öffne **Modelle → Modell hinzufügen**, stelle **Engine** auf vLLM und wähle ein Modell. Die App trägt die Hugging-Face-ID ein. Beim ersten Start lädt vLLM die Gewichte herunter. Für bereits vorhandene Gewichte wähle **„Datei auf diesem PC“**.

Für weitere von vLLM unterstützte Chat- und Bild-Sprach-Modelle, auch aus früheren Veröffentlichungen, tippe die vollständige ID in der Form `Anbieter/Repository` ein und wähle **„… per ID für vLLM eintragen“**. Eigene IDs verwenden die normalen vLLM-Argumente. Bei den gelisteten Modellen trägt die App die passenden Parser für Denktext und Werkzeugaufrufe ein.

Liquids Beispiel für LFM3 verwendet 4.096 Tokens Kontext. ZAYA1 nutzt BF16 und einen float32-Mamba-Cache. Allein die BF16-Gewichte von Ripple belegen rund 130 GB. MiniMax-M3.1-Flash benötigt eine Blockgröße von 128, die die App beim Auswählen einträgt. Die dokumentierten Konfigurationen nutzen vier Blackwell-Rechenzentrums-GPUs oder acht Hopper-GPUs mit unterschiedlichen KV- und Attention-Einstellungen. Der ausgewählte FP8-Checkpoint von Mistral Large 4 umfasst rund 1,06 TB. Stelle bei mehreren GPUs vor dem Start unter **Experte** die passende Tensorparallelität und weitere Rohargumente ein. [Liquids vLLM-Anleitung](https://docs.liquid.ai/deployment/gpu-inference/vllm) · [MiniMax-Konfigurationen](https://recipes.vllm.ai/MiniMaxAI/MiniMax-M3.1-Flash) · [Mistral-Large-4-Konfigurationen](https://recipes.vllm.ai/mistralai/Mistral-Large-4-1T-A52B)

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

**„Modellordner öffnen“** oben unter „Modelle“ zeigt den Ordner im Dateimanager, mit allem, was darin liegt.
Einstellungen, Allgemein, **„Modellordner“** ändert, wo die App nach Modelldateien sucht. Die Seite
eines Modells zeigt den Pfad seiner Datei in der Karte „Datei“ („Pfad kopieren“).

## Ein Modell entfernen

Im Menü des Modells unter „Modelle“: **„Entfernen…“** nimmt es aus der Liste und behält die Datei,
außer „Modelldatei auch löschen“ ist angehakt; der Dialog sagt dann „Sein Bildleser wird mit gelöscht,
es sei denn, ein anderes Modell nutzt ihn ebenfalls.“, und der Bildleser des Modells geht mit. Rollen, die auf das Modell
zeigen, werden mit entfernt; der Dialog nennt sie. Hast du die Datei selbst gelöscht oder verschoben,
räumt „Entfernen…“ nur den Eintrag weg und bietet „Auch löschen, was dafür vorbereitet wurde“ an,
wenn es für die Engine einen vorbereiteten Ordner gab. **„Archivieren…“** löscht die Dateien des Modells,
behält aber die Karte mit Einstellungen und Tempoverlauf, sodass „Erneut herunterladen“ es
zurückholt. Eine Datei außerhalb des Modellordners löscht das Archiv nie, den für die Engine
vorbereiteten Ordner im Modellordner (`.prepared` bei Strata) schon. Der Dialog nennt jede Datei mit
ihrer Größe, jeden Teil einzeln.
