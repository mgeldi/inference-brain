# Was Inference Brain ist und was es braucht

Inference Brain lässt KI-Sprachmodelle direkt auf dem eigenen PC laufen, ohne Cloud. Es erledigt
drei Dinge:

- Es **prüft den PC** (Grafikkarte, Arbeitsspeicher, Platte) und empfiehlt ein Modell mit einer
  passenden Engine.
- Es **installiert** die Engine und **lädt** das Modell herunter, mit einem Knopf.
- Es gibt allen Modellen **eine Adresse**, die Apps so nutzen können wie den OpenAI-Dienst. Eine
  App nennt das gewünschte Modell; läuft gerade ein anderes, startet Inference Brain das genannte.

Die Antworten berechnet Inference Brain nicht selbst. Das macht eine **Engine**: ein eigenes
Programm, das das Modell auf die Grafikkarte lädt und antwortet. Inference Brain installiert
Engines, startet und stoppt sie und reicht jede Anfrage an die richtige weiter.

![Die Einrichtung empfiehlt ein Modell und eine Engine für diesen PC](../../images/setup-recommendation.png)

## Was der PC braucht

Eine feste Mindestausstattung gibt es nicht. Die Einrichtung liest den PC aus und empfiehlt nur,
was passt. Zur Orientierung:

- **Windows 11, 64 Bit (x86-64).** Unter Windows 10 noch nicht ausprobiert. Linux unterstützt der Code, ein Linux-Paket dieser
  Version wurde aber noch nicht wieder geprüft.
- **Eine Grafikkarte.** Jede Engine außer llama.cpp braucht eine NVIDIA-Karte mit aktuellem
  Treiber. llama.cpp läuft auch auf AMD-Karten (Vulkan; die ROCm-Variante wird angeboten, ist aber
  ungetestet) und, deutlich langsamer, allein auf dem Prozessor. Unter Windows erkennt die
  Einrichtung bisher nur NVIDIA-Karten.
- **Arbeitsspeicher (RAM).** Kleine Modelle brauchen wenig. Die sehr großen Modelle von Strata
  halten den größten Teil im Arbeitsspeicher; dort zählt der Arbeitsspeicher so viel wie die Karte.
- **Platz auf der Platte.** Modelle sind große Dateien: wenige Gigabyte für kleine, 78 GB für das
  größte Strata-Modell der Einrichtung, etwa 98 GB für den Edge0-Modellordner. Auch manche Engines
  sind groß: vLLM und FreeToken bringen unter Windows ihr eigenes Python und eigene
  CUDA-Bibliotheken mit (mehrere Gigabyte). Ein Modell, das mehr freien Platz braucht, als da ist,
  lässt die Einrichtung weg.
- **Eine Internetverbindung** für die erste Einrichtung: Engines kommen von den Seiten ihrer
  Herausgeber, Modelle von Hugging Face. Danach laufen die Modelle ohne Internet.

Welche Art PC welche Art Modell bekommt (ohne Grafikkarte kleine Modelle auf dem Prozessor, mit
großer NVIDIA-Karte und viel Arbeitsspeicher große Modelle auf Strata), steht in
[what kind of PC gets what](../../operation.md#what-kind-of-pc-gets-what) (englisch).

## Die Engines

Auswählen muss man keine: Das erledigt die Einrichtung. Der Bildschirm „Engines“ zeigt alle.

| Engine | Gut für | Läuft auf | Liest | Modelle mit einem Knopf in der Einrichtung |
| --- | --- | --- | --- | --- |
| llama.cpp | Fast jedes Modell, auf der Karte, dem Prozessor oder beiden | Jeder PC: NVIDIA (CUDA), AMD und andere (Vulkan) oder der Prozessor | GGUF-Dateien | Ja, viele Größen |
| Strata | Sehr große Mixture-of-Experts-Modelle (MoE), mit den Experten im Arbeitsspeicher | NVIDIA | Eine GGUF-Datei eines Qwen3.8-Flash-Next-Modells; das Pack bereitet die App beim Hinzufügen vor | Ja (die Modelle Swift 1.5 und Flash Next) |
| PolyStrata | MoE-Modelle in einer einzigen Datei, eine Strata-Variante | NVIDIA | Eine einzelne GGUF-Datei plus Tokenizer | Nein; eine Datei selbst hinzufügen |
| Edge0 | Die eigenen MoE-Modelle 145B und 120B von Edge0 | NVIDIA | Den veröffentlichten Edge0-Modellordner | Ja (Edge0 145B) |
| Basalt | Dichte Modelle und MoE-Modelle, deren Experten bei Bedarf im Arbeitsspeicher liegen | NVIDIA Blackwell (Compute Capability 12.0) | Eine `.basalt`-Datei mit dem Modell und seinen unterstützten Funktionen | Qwen3.8-Modellpaare in der Einrichtung. Gemma-4- und ERNIE-Packs unter „Modelle nach Engine-Version“ im Hugging-Face-Tab. |
| NInfer | Eigenes Modellformat, schnell auf einer Karte | NVIDIA; die Windows-Version und der Linux-Build zielen auf die RTX 5090 | `.ninfer`-Dateien (Formatversion 3) | Nein; eine Datei selbst hinzufügen |
| vLLM | Viele gleichzeitige Anfragen | Nur NVIDIA | Einen Hugging-Face-Modellordner | Ja (ein kleines Qwen3-Modell) |
| FreeToken | Kleine, sparsame Modelle | NVIDIA | Einen Modellordner oder eine unterstützte GGUF-Datei | Ja (ein kleines Qwen3-Modell) |

„Modelle mit einem Knopf“ sind die, die die Einrichtung auf einem passenden PC selbst
herunterladen und starten kann. Jede Engine kann außerdem eine eigene Modelldatei ausführen, wenn
sie im Format der Engine vorliegt: siehe [Modelle hinzufügen](adding-models.md).

Engines und Modelle sind nicht im Installer enthalten. Jede kommt von ihrem Herausgeber und behält
ihre eigene Lizenz. Die App zeigt die Lizenz eines Modells vor dem Download und lädt kein Modell,
dessen Seite keine Lizenz nennt.

## Ein Modell auf einmal

Eine Grafikkarte führt ein Modell auf einmal aus. Fragt eine App nach einem anderen Modell, lässt
Inference Brain laufende Antworten zu Ende laufen, stoppt die alte Engine und startet die neue. Das
dauert einige zehn Sekunden. Mehr dazu unter
[Laden, stoppen, wechseln, schlafen und aufwecken](running-models.md).

Weiter: [unter Windows installieren](install-windows.md).
