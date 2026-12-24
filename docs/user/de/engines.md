# Der Bildschirm „Engines“

„Engines“ (unter „Erweitert“ in der Seitenleiste) zeigt alle Engines an einem Ort: welche
installiert sind, welche Version die App installiert und welche Modelle sie nutzen. Eine Engine ist
das Programm, das ein Modell ausführt; [die Übersicht](overview.md#die-engines) sagt, wofür jede gut
ist.

![Der Bildschirm „Engines“](../../images/engines.png)

Engines werden einzeln installiert und nur auf Wunsch. Die Einrichtung installiert die, die sie
braucht.

Die Engines stehen in zwei Stufen. **llama.cpp, Strata, Basalt und Edge0** sind der Kern: Sie werden mit
einem Modell per Knopf eingerichtet, gestartet und gemessen. **vLLM, FreeToken, PolyStrata
und NInfer** tragen das Etikett **„Vorschau“**: Sie laufen, sind aber weniger geprüft und brauchen
meist ein eigenes Modell. Ausgeblendet wird keine.

## Die Übersicht

Der Streifen oben („Engines im Überblick“) zeigt den Zustand jeder Engine: „Läuft gerade“, „Bereit“,
„Braucht Reparatur“ oder „Nicht installiert“, und wie viele Modelle sie nutzen. Die Tabelle listet
die Builds jeder Engine mit:

- **Build**: die Variante (bei llama.cpp etwa eine CUDA-, Vulkan- oder CPU-Variante).
- **Stand**: „Getestet“ (die Version, die Inference Brain getestet hat), „Ungetestet“,
  „Installation geprüft“ (Download- und Installationsprüfung bestanden) oder „Ein Modell hat auf
  diesem PC geantwortet“.
- **Läuft auf**: Grafikkarte oder Prozessor. „Läuft hier auf dem Prozessor“ kommt mit dem Grund,
  etwa fehlenden CUDA-Bibliotheken.
- **Modelle**: die Modelle, die diesen Build nutzen.

Ein Klick auf eine Zeile zeigt rechts ihre Details: Version, Herkunft („Von Inference Brain
installiert“, „Übernommen“), das Programm, die Modelldateien, die sie liest, und „Projektseite“.

## Modelle einer Engine

Öffne **Engines** und wähle bei der gewünschten Engine **„Modelle“**. Bei Basalt öffnet sich dann **„Modelle für Basalt“**. Du kannst ihn schon vor der Installation der Engine durchsehen.

- Unter **„Hinzugefügte Modelle“** stehen deine Modellkarten für diese Engine. Ein Klick auf den Modellnamen öffnet die gewohnte Modellseite. Auch Karten mit **„Archiviert“** oder **„Nicht verfügbar“** bleiben erreichbar. Auf ihrer Modellseite findest du die Möglichkeiten zur Wiederherstellung.
- Im **„Modellkatalog“** findest du die verfügbaren Dateien und Quantisierungen für diese Engine. **„Empfehlung des Anbieters“** kennzeichnet die Modelle oder Varianten, die der Engine-Anbieter empfiehlt. Weitere Einträge sind als **„Option des Anbieters“**, **„Community-Build“** oder **„Auswahl von Inference Brain“** gekennzeichnet. Ein Klick auf diese Kennzeichnung öffnet die Quelle. Basalt verwendet für Gemma 4 12B IT in FP8 die Datei `Gemma-4-12B-it-F8.basalt`.
- Wähle bei der gewünschten Variante **„Modell hinzufügen“**. Bei einem Modelldownload öffnet die App den Hugging-Face-Eintrag mit der passenden Datei und Engine. Prüfe Größe und Lizenz und wähle **„Herunterladen“**. Bei vLLM ist die Modell-ID im Formular bereits eingetragen. Die Gewichte werden beim ersten Start heruntergeladen. Ist ein Einrichtungsrezept verfügbar, öffnet **„Einrichtung prüfen“** den Assistenten mit diesem Modell und dieser Engine. Dort kannst du die Schritte prüfen, bevor du die Einrichtung startest.

Fehlt die Engine oder ist ein Update nötig, führt der Hinweis über dem Katalog zur passenden Engine. Wähle bei Basalt **„Basalt verwalten“**, um die Engine zu installieren, zu übernehmen oder zu aktualisieren. Bei **„Einrichtung prüfen“** berücksichtigt der Assistent die Hardware und den freien Speicherplatz.

Für Qwen4-35B-A3B mit Strata empfiehlt sich **Compact** bei 12–16 GB Grafikspeicher, **Balanced** bei 24 GB und **Ultra** ab 32 GB. Die Einrichtung lädt auch die Nachschlagetabelle für den Arbeitsspeicher und den Tokenizer und wandelt das Pack einmal für die Engine um (bei Compact etwa zwei Minuten); dafür werden rund 9 GB freier Speicher auf dem Modelllaufwerk gebraucht. Ein noch nicht umgewandeltes Pack startet nicht; die Meldung sagt, dass die Einrichtung wiederholt werden muss. Die nativen Packs unterstützen bis zu 524.288 Tokens. Die Einrichtung lädt auch den Bildleser (0,9 GB) und schaltet Bilder ein; bei einem selbst hinzugefügten Pack geht das in den Einstellungen des Modells. Für llama.cpp gibt es Q4_K_M und das präzisere Q8_0 mit je drei Teildateien. Mit dem passenden Projektor verarbeiten sie auch Bilder. Das Modell unterstützt nativ 1.048.576 Tokens. Die Einrichtung beginnt mit einem kürzeren Kontext, damit Speicher für die Inferenz frei bleibt. [Stratas Pack-Auswahl](https://huggingface.co/strata-engine/Qwen4-35B-A3B-Strata) · [Qwens Modellkarte](https://huggingface.co/Qwen/Qwen4-35B-A3B)

Unter **llama.cpp** findest du auch die Community-Varianten **Uncensored** (OpenUncensored, Q4_K_M) und **Uncensored Heretic** (OS-Software, UD-Q4_K_XL). Beide Herausgeber haben ihre Dateien mit llama.cpp getestet. FreeToken unterstützt ihr GGUF-Format. PolyStrata unterstützt die Heretic-Variante mit zwei Teildateien. Strata bereitet diese Variante aus der ersten Teildatei und der zugehörigen PLE-Tabelle auf. Du kannst diese Varianten unabhängig vom Originalmodell auswählen. Eine lokale GGUF-Datei darf anders heißen. Die App liest Tokenizer, Modellaufbau und native Kontextlänge aus dem Dateikopf und behält die dort festgelegten Sampling-Werte bei. [Modellkarte von OpenUncensored](https://huggingface.co/OpenUncensored/Qwen4-35B-A3B-Uncensored-GGUF/blob/81a0b3d826fcfb27cdc3a04ee91df94218a451d7/README.md) · [Modellkarte von OS-Software](https://huggingface.co/OS-Software/Qwen4-35B-A3B-Uncensored-Heretic-GGUF/blob/2d7f32140f9d4198ff2569f598b63867f9874def/README.md)

Für PolyStrata nennt der Hersteller folgende Richtwerte für den Arbeitsspeicher. Die Vorauswahl ist UD-IQ2_XS bei 16 GB, UD-Q2_K_XL bei 20 GB, UD-Q3_K_XL bei 24 GB und UD-Q4_K_XL ab 32 GB. Für höhere Präzision kannst du ab 40 GB UD-Q6_K_XL und ab 48 GB UD-Q8_K_XL wählen. Wähle die erste Teildatei aus, um beide herunterzuladen. NInfer verwendet unter Linux die veröffentlichte Qwen4-Einzeldatei. FreeToken unterstützt Qwen4 als GGUF sowie die im Modellverzeichnis des Herstellers aufgeführten FP8- und NVFP4-Modellordner. [PolyStratas Speicherbedarf](https://github.com/simplexai-labs/PolyStrata/blob/v0.2.20-poly.17/docs/models/qwen4.md) · [FreeTokens Modellverzeichnis](https://github.com/FlashML-org/FreeToken/blob/v0.2.5/docs/models.md)

Für Qwen4 stellt vLLM ein eigenes Container-Image bereit; das liegt außerhalb des verwalteten Modellkatalogs. Basalt bringt ein eigenes Paket des Modells mit: seit Version 0.7.1 bietet die App **Qwen4-35B-A3B** im Basalt-Katalog an, die Datei **NVFP4** `Qwen4-35B-A3B-NVFP4.basalt` mit MTP- und DFlash-2-Drafter sowie Bilderleser darin. Ihre Zeile startet mit `--kv int8 --vision dynamic`, das Modell liest also vom ersten Start an Bilder. Das Paket braucht rund 21 GiB auf der Grafikkarte und 2 GiB Arbeitsspeicher; die enthaltene N-Gram-Tabelle liest die Engine von der SSD. Der native Kontext des Modells beträgt 1.048.576 Tokens. [Basalt-Modellübersicht](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/qwen4-35b-a3b.md) · [vLLM-Anleitung](https://vllm.ai/blog/2026-12-04-qwen4-35b-a3b)

Ab Basalt 0.7.3 findest du unter **Nach Engine durchsuchen** auch drei STQ-Community-Pakete für **Qwen4-35B-A3B**. Wähle die Variante für 16 GB, 12 GB oder 8 GB für eine einzelne Blackwell-GPU. Sie starten mit NVFP4-KV-Cache und dynamischer Bilderkennung. [Basalt-Anleitung zu STQ-Paketen](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/qwen4-35b-a3b.md#community-stq-packs)

**Mistral 5 Nano Preview** ist auf Basalt, llama.cpp und Strata unter der Mistral 5 Ecosystem Open-Weight License verfügbar. Auf Basalt enthält das Paket `Mistral-5-Nano-Preview-MXFP4.basalt` aus `jesdga/Mistral-5-Nano-Basalt` die 95B-A7B-Gewichte in MXFP4, Tokenizer, Chatprotokoll, MTP-Drafter und Bilderleser in einer 55,15 GiB großen Datei; es braucht Basalt 0.9.0 oder neuer, und seine Zeile startet mit `--kv int8 --vision dynamic`. Der Anbieter richtet den Speicherbedarf für eine 32-GB-Blackwell-Karte mit Arbeitsspeicher etwa in Dateigröße ein; der native Kontext beträgt 1.048.576 Tokens. Auf llama.cpp brauchen die offiziellen GGUFs `NemoChonk-Nano-95B-A7B-Preview-MXFP4.gguf` und `NemoChonk-Nano-95B-A7B-Preview-Q2_K.gguf` aus `ggml-org/NemoChonk-Nano-95B-A7B-Preview-GGUF` Build b13677 oder neuer, den die App installiert; der Q8_0-Bildleser wird geladen, wenn Bilder passen. Für Strata wählst du in der Modellliste das Paket Compact (35,5 GiB) oder Ultra (47,2 GiB) aus `strata-engine/NemoChonk-Nano-95B-A7B-Preview-Strata`: die installierte Strata-Version richtet es selbst ein, auch mit Bildern. [Basalt-Anleitung](https://github.com/jesdga95/basalt/blob/v0.11.0/docs/models/mistral5.md) · [Mistral-5-Modellkarte](https://huggingface.co/mistralai/NemoChonk-Nano-95B-A7B-Preview)

Bei Qwen3.8 Flash Next für Strata erkennst du die unterstützte IQ3_S-Variante an der ersten Datei des geteilten Modells. Modelle ohne eigenes Rezept der App, etwa Stratas Qwen3.6 und Ornith, bereitet die Einrichtung der installierten Strata-Version vor. Stratas Hy4-Packs SQ-64, SQ-96 und SQ-128 benötigen eine separate Engine und Engram-Daten. Basalts Hy4 in NVFP4 enthält diese Gewichte in seinem eigenen Format.

Dasselbe Modell kann für zwei Engines eigene Karten haben. Hast du das Inkling-2-Mini-GGUF bereits für llama.cpp hinzugefügt, kannst du es auch für Strata einrichten. Wähle **„Vorhandene Datei hinzufügen“**, um die Datei weiterzuverwenden. Jede Karte behält ihre eigene Engine und Konfiguration. Solange eine weitere Karte die Modelldatei verwendet, bleibt sie auf dem PC. Weitere kompatible Dateien und Modellordner lassen sich [von Hand hinzufügen](adding-models.md).

**Muse 1.5 Glimmer** läuft auf Strata (ab Engine 0.1.91), llama.cpp und Basalt 0.10.0. Auf Strata lädt das erste Muse-Modell seine eigene Engine (580–890 MB, je nach System und CUDA-Version). Liegt eine `dflash-…`-Datei desselben Repositorys neben dem Modell, antwortet es schneller.

**Abliterierte und unzensierte Varianten** der drei Modelle stehen im **„Modellkatalog“** neben den Originalen:

| Modell | llama.cpp | Strata | Basalt |
| --- | --- | --- | --- |
| Qwen4-35B-A3B | beide Varianten | beide Varianten | beide Varianten |
| Muse 1.5 Glimmer | beide Varianten | beide Varianten | unzensiert |
| Mistral 5 Nano Preview | beide Varianten | nur das Original | unzensiert |

Es sind Community-Builds anderer Herausgeber. Alle lesen Bilder, sobald der Bildleser da ist.

Auch die zweiteiligen Qwen4-GGUFs kann Strata vorbereiten: das Original, die abliterierten und die unzensierten. Wähle die erste Datei und lege die PLE-Datei daneben. Für die Vorbereitung einer Q4-Datei werden zusätzlich etwa 27 GB Speicherplatz benötigt. Der Chat nutzt den Tokenizer aus der Datei. Für die einzelne OpenUncensored-Datei in Q4_K_M eignet sich llama.cpp.

## Eine Engine installieren

1. Die Engine in der Liste anklicken. Rechts steht „… ist nicht installiert“.
2. **„Getestete Version installieren“** drücken. Ein Dialog zeigt Version, Downloadgröße, Herkunft
   und Voraussetzungen.
3. **„Installieren“** drücken. „Lädt herunter“ zeigt die übertragene Datenmenge. Ist die Größe
   bekannt, zeigt der Balken den Downloadfortschritt. Die Restzeit für den Download ergibt sich
   aus der gemessenen Geschwindigkeit. Bei einem Archiv folgen „Prüfsumme wird geprüft“ und
   „Wird entpackt“, nach dem letzten Archiv „Wird getestet“ und „Wird abgeschlossen“. Eine Engine,
   die lokal kompiliert wird, zeigt währenddessen **„Wird auf diesem PC gebaut“**.

Eine Installation lädt kein Modell. Bei einem Abbruch bleibt das Heruntergeladene erhalten, ein neuer
Versuch macht dort weiter (eine Engine, die auf diesem PC gebaut wird, unten, behält nichts). Manche Installationen sind groß: vLLM und FreeToken bringen unter Windows
ihr eigenes Python und eigene CUDA-Bibliotheken mit (mehrere Gigabyte). Die Installation von Basalt
bringt das Python seines Servers ebenfalls mit und die CUDA-13-Laufzeitbibliotheken: unter
Windows neben dem Programm, unter Linux in einem Ordner der Installation.

Manche Engines brauchen eine unterstützte NVIDIA-Karte und einen passenden Treiber. Ist der Treiber
des PCs zu alt, lehnt die App die Installation ab und nennt den nötigen Treiber. NInfer braucht eine
RTX 5090 (unter Windows seine Portierung, unter Linux der Build unten). Basalt braucht für die Inferenz
eine NVIDIA-Blackwell-GPU mit Compute Capability 12.0 und einen passenden Treiber ab R580.
Bei mehreren GPUs muss diese Karte als erste für Basalt ausgewählt sein. Auf einem PC mit einer
RTX 4090 als einziger Grafikkarte zeigt die App **„Inkompatibel“**.
Eine Installation oder die Auswahl eines Engine-Ordners entfällt. Ein Treiberupdate ändert die
Compute Capability der Karte nicht. Fehlen Angaben zur GPU oder zum Treiber, erklärt die App
das beim Installationsversuch.

Die CUDA-Variante von llama.cpp braucht unter Windows einen Treiber
ab 620; mit einem älteren installiert die App die Vulkan-Variante und sagt, dass ein neuerer Treiber
CUDA bringt. Eine früher installierte CUDA-Variante läuft weiter; nach dem Treiber-Update bietet die
Zeile „Auf die CUDA-Variante wechseln“ an.

## Engines, die auf diesem PC gebaut werden (Linux)

Edge0 und NInfer haben von ihren Entwicklern kein Linux-Programm, deshalb baut die App sie
unter Linux selbst. **„Getestete Version installieren“** lädt dann den Quellcode herunter, baut ihn auf
diesem PC, prüft das Ergebnis und legt es im eigenen Ordner der App ab; der Dialog sagt das: „Inference
Brain lädt den Quellcode herunter, baut ihn auf diesem PC, prüft das Ergebnis und legt es in seinem
eigenen Ordner ab. Kein Modell wird geladen.“ Das Feld der Engine zeigt dasselbe, bevor etwas gedrückt
wird.

Solange der Compiler arbeitet, steht in der Zeile **„Wird auf diesem PC gebaut“**, ohne Prozentzahl.
**„Abbrechen“** stoppt den Compiler und alle Programme, die er gestartet hat, und entfernt, was er gemacht
hat.

Ein Download, der mittendrin abbricht, wird beim nächsten Versuch fortgesetzt; eine Datei, die ganz
angekommen ist, bleibt aber nicht erhalten: Nach einem Abbruch oder Fehler, während die Engine gebaut
wird, lädt der nächste Versuch den Quellcode neu herunter (rund 346 MB bei Edge0 und 13 MB bei NInfer). Die Meldung nach einem Abbruch sagt das auch: **„Es bleibt nichts erhalten. Ein neuer
Versuch lädt den Quellcode erneut herunter und baut von vorn.“**

Die App baut mit den Werkzeugen, die schon auf dem PC sind. Sie installiert weder Compiler noch CUDA
Toolkit und verlangt nie Administratorrechte; was fehlt, kommt aus der Paketverwaltung des Systems.
Die Zeile „Braucht“ im Feld nennt, was die Engine braucht:

- **Edge0**: „Linux auf einem 64-Bit-PC und eine NVIDIA RTX der Serie 20, 30, 40 oder 50
  mit Treiber 580.65 oder neuer.“ und „CUDA Toolkit 13 (nvcc), CMake ab 3.24, Ninja und ein
  C++-Compiler müssen auf diesem PC installiert sein. Inference Brain installiert nichts davon.“
- **NInfer**: „Linux auf einem 64-Bit-PC und eine NVIDIA GeForce RTX 5090 mit Treiber 580.65 oder
  neuer.“ und „CUDA Toolkit ab 13.1 (nvcc), CMake ab 3.28, Ninja, ein C++20-Compiler, pkg-config und die
  Entwicklungspakete von FFmpeg, hwloc, liburing, libjpeg und libcurl müssen auf diesem PC installiert sein.
  Inference Brain installiert nichts davon.“ Sein Modell muss ein `.ninfer`-Artefakt der Version 3 sein.

Fehlt auf dem PC etwas davon, lehnt die App die Installation in der ersten Sekunde ab, bevor etwas
heruntergeladen wird, und die Meldung nennt, was fehlt: siehe [Eine Engine lässt sich nicht
installieren](troubleshooting.md#eine-engine-lässt-sich-nicht-installieren). „Vorhandene übernehmen …“
bleibt neben der Installation angeboten.

Ein Build dauert einige Minuten und lastet alle Prozessorkerne aus; ein Modell, das währenddessen läuft,
antwortet langsamer. Auf dem PC des Projekts (eine RTX 5090, 16 Prozessor-Threads) dauerte die
Installation vom Klick bis zur fertigen Engine bei Edge0 etwa 4 Minuten (256 Sekunden), bei PolyStrata
etwa 2,5 Minuten (158 Sekunden) und bei NInfer etwa 3,5 Minuten (213 Sekunden); ein PC mit weniger
Kernen braucht ein Mehrfaches.
Während des Baus sollten einige Gigabyte Platz frei sein (allein der Build-Ordner von NInfer ist etwa
3,5 GB groß); er wird danach gelöscht, ob der Build gelang, scheiterte oder abgebrochen wurde.

Die Engine nutzt danach die CUDA-Bibliotheken dieses CUDA Toolkits, **das Toolkit muss also installiert
bleiben**. Wird es entfernt oder durch eine andere Hauptversion ersetzt, startet die Engine nicht mehr;
**„Reparieren“** oder **„Getestete Version neu installieren“** im Menü der Zeile baut sie neu. Ein Build
entsteht für die Grafikkarten dieses PCs, deshalb ebenso nach einem Kartenwechsel. Der Edge0-Modellordner
(etwa 98 GB) gehört nicht zur Installation.

## Eine vorhandene Engine übernehmen

Ist eine Engine schon installiert (etwa durch LM Studio oder von Hand), **„Vorhandene übernehmen“**
drücken und den Ordner der Engine wählen; Inference Brain findet das Serverprogramm darin. Nichts
wird kopiert, verschoben oder verändert; übernommene Dateien löscht Inference Brain nie.

## Aktualisieren, reparieren, zurücksetzen, entfernen

Das Menü der Zeile („Weitere Aktionen für …“) enthält:

- **Aktualisieren**: installiert eine neuere getestete Version dieses Builds. Die jetzige bleibt
  aufbewahrt, damit „Zurücksetzen“ sie wiederherstellen kann. Der Build behält seine Registrierung
  und seine Modelle: sie laufen auf der neuen Version, und bei einer Engine mit mehreren Builds wird
  nur die gewählte Zeile aktualisiert.
- **Reparieren**: installiert die getestete Version über eine kaputte.
- **Zurück auf …**: kehrt zu der Version zurück, die vor dem letzten Update aufbewahrt wurde.
- **Auf die … wechseln**: wechselt bei llama.cpp zwischen den Varianten (etwa CUDA und Vulkan).
- **Entfernen …**: entfernt die Engine. „Auch ihre Dateien löschen“ anhaken, um den Platz
  freizugeben. Eine Engine, die Modelle nutzen, lässt sich erst entfernen, wenn diese eine andere
  nutzen; ist ein anderer Build derselben Engine da, erledigt „Alle … auf … umziehen und entfernen“
  beides in einem Schritt.
- **Programmpfad kopieren**.

Das Strata-Update installiert Control 0.1.93 und die Qwen-CUDA-Engine 0.1.93 gemäß Release 0.2.41. Mit Strata 0.1.69 unter Linux und 0.1.70 unter Windows lassen sich die bisherigen Katalogeinträge weiter verwenden. Qwen4 und Muse 1.5 Glimmer benötigen die neuere Laufzeit und je eine eigene Engine. Das Update lädt die Engines, die deine Modelle brauchen, gleich mit, damit sie danach weiter starten.
Vorhandene Modelldateien und vorbereitete Packs bleiben auf dem PC. Bei früheren
Geschwindigkeitsmessungen steht die dafür verwendete Engine-Version. Für seine Varianten
von Hy4-Flash und Inkling 2 Mini liefert Strata eigene ausführbare Programme.

Die App installiert unter Linux und Windows die fertige Version 0.2.20-poly.17 von PolyStrata. Unter Linux werden die CUDA-13-Laufzeitbibliotheken (libcudart und cuBLAS), glibc ab 2.34 und eine NVIDIA-Karte der RTX-20-, 30-, 40- oder 50-Serie mit Treiber ab 580.65 benötigt. Mit „Aktualisieren“ installierst du sie neben der bisherigen Version. Mit „Zurück auf …“ wechselst du zur vorherigen Version.

Die App installiert vLLM 0.35.0 unter Linux und 0.34.0 unter Windows. Die Windows-Portierung enthält
PyTorch 2.14. Ihre Entwickler haben sie auf einer RTX 3090 getestet. Die Anleitung für WSL2
installiert die Linux-Version. Bei FreeToken installiert die App unter Linux die Version 0.2.5
und unter Windows die zugehörige Beta-Version. Die Windows-Version führt GGUF-Modelle aus; ein
Hugging-Face-Modellordner braucht dort das CUDA Toolkit und die MSVC-Build-Tools. Unter Linux benötigt FreeToken Python 3.10 bis
3.13 und vLLM Python 3.11 bis 3.14. Eine vorhandene Installation behält ihre Version, bis du
„Aktualisieren“ drückst. Mit „Zurück auf …“ wechselst du zur vorherigen Version.

Basalt installiert die App in der Version 0.11.0, unter Linux wie unter Windows, aus dem Archiv der
Veröffentlichung seiner Entwickler; gebaut wird es auf keinem PC.

Das Archiv enthält weder eine
Python-Umgebung noch CUDA-Bibliotheken, deshalb bringt die Installation das Python mit, unter dem
der Server läuft, seinen PDF-Leser und die CUDA-13-Laufzeitbibliotheken: unter Windows die DLLs neben
dem Programm, unter Linux die drei Bibliotheken in einem Ordner der Installation, mit dem die Engine
gestartet wird.

Basalt braucht als Hauptkarte eine NVIDIA-Blackwell-GPU mit Compute Capability
12.0. Für Inkling 2 Mini, Tencent Hy4-Flash und Qwen4-35B-A3B gibt es eigene Basalt-Packs. Die
Qwen4-Datei `Qwen4-35B-A3B-NVFP4.basalt` ist aus Qwens eigenem Checkpoint gebaut und enthält den
Bilderleser sowie beide Drafter. Das Hy4-Pack
`Hy4-flash-NVFP4.basalt` enthält auch die Engram-Tabelle, das Bildmodul und den Drafter.
Die Bezeichnungen SQ-64, SQ-96 und SQ-128 gehören zu Stratas Hy4-Packs.

## Neuere, ungetestete Versionen

Unter „Versionen“ erlaubt der Schalter **„Neuere, ungetestete Versionen anbieten“**, dass die App
neuere Versionen der Engines anbietet, die sie selbst installiert hat. Er ist an, solange du ihn nicht
ausschaltest. Ein Angebot wird nie von selbst installiert.

**Für ein neues Modell reicht meist ein Update der Engine.** Sobald der Hersteller ein Modell
unterstützt, aktualisiere hier die Engine, suche das Modell unter „Hugging Face“, lade es für diese
Engine herunter und starte es. Ein Update der App ist dafür nicht nötig. Es fehlt dann nur eine eigene
Empfehlung der App für dieses Modell.

Mit eingeschaltetem Schalter prüft die App im Hintergrund die Releases der Hersteller: wenn sich der
Bildschirm „Engines“ öffnet, bei jedem Klick auf eine Engine, wenn eine Installation oder ein Update
fertig ist, wenn du neben dem Schalter auf **„Jetzt prüfen“** drückst, und einmal am Tag, solange das
Fenster offen ist. Ein Punkt mit einer Zahl neben „Engines“ in der Seitenleiste sagt, für wie viele
Engines es ein Update gibt. Eine laufende Prüfung wird
nicht noch einmal eingereiht: eine einzige wartet hinter ihr, sodass ein Schwall von Klicks zwei
Prüfungen sind. Die Karte unter dem Schalter sagt, was die letzte Prüfung ergeben hat — das Angebot
mit Engine und Version, dass es nichts Neueres gibt, mit der Uhrzeit der Prüfung, dass die letzte
Prüfung keine Antwort bekommen hat, oder dass die Prüfungen dieser Stunde verbraucht sind, mit der
Uhrzeit, zu der die nächste starten kann. GitHub beantwortet sechzig Anfragen pro Stunde von einer
Adresse, deshalb startet die App höchstens sechs Prüfungen in der Stunde und verwendet wieder, was
die letzte Prüfung schon gelesen hat, solange sich das neueste Release nicht geändert hat.

Neue Versionen sucht die App für **llama.cpp**, **Basalt**, **Strata** und **PolyStrata**, auf Windows
auch für **NInfer**, **Edge0**, **vLLM** und **FreeToken**: Ihre Hersteller veröffentlichen die Builds
auf GitHub, und die App liest das neueste, prüft dessen Prüfsumme und bietet es an. Ein neueres vLLM
oder FreeToken lädt eventuell weitere Pakete aus dem Python-Paketindex. Für jede andere Engine sagt sie das, statt
zu behaupten, eine Prüfung habe nichts Neueres gefunden. Eine neuere **getestete** Version bietet die
Zeile der Engine an; „Aktualisieren“ installiert sie.

Strata veröffentlicht sein Control-Bundle und seine Engine-Pakete getrennt, und ein Release kann ein
neueres Control mit dem Engine-Paket eines älteren Releases verbinden. Wo das das neueste Strata ist,
bietet die App es als **„Control <Version>“** an: Die Engine bleibt die Version, die du hast, und das
Update installiert das neuere Control daneben.

## Wenn eine Engine kein Modell im Angebot hat

Die Einrichtungsvorschläge hängen von der Hardware dieses PCs ab. Über **„Modelle“** bei der Engine kannst du trotzdem ihre veröffentlichten Dateien ansehen oder [ein passendes lokales Modell hinzufügen](adding-models.md).
