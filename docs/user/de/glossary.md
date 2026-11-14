# Glossar

## Arbeitsspeicher (RAM)

Der Hauptspeicher des PCs. Große Modelle legen hier den Teil ab, der nicht auf die Karte passt.

## Engine

Das Programm, das ein Modell auf die Grafikkarte lädt und die Antworten berechnet, etwa llama.cpp
oder Strata. Inference Brain installiert Engines, startet und stoppt sie und reicht jede Anfrage an
die richtige weiter. „Build“ oder „Variante“ nennt die App eine bestimmte übersetzte Fassung einer
Engine (etwa die CUDA-Variante von llama.cpp).

## Gedächtnis (Kontext)

Wie viel Text ein Modell auf einmal im Blick hat: das Gespräch, mitgeschickte Dateien und die eigenen
Antworten, gezählt in Tokens. Mehr Gedächtnis erlaubt längere Texte, braucht aber mehr
Grafikspeicher. Einzustellen auf der Seite des Modells.

## GGUF

Ein verbreitetes Dateiformat für Sprachmodelle, das llama.cpp und die Strata-Familie lesen. Hugging
Face bietet viele Modelle als GGUF-Dateien an.

## GPU, Grafikkarte, Grafikspeicher

Die Grafikkarte berechnet die Antworten am schnellsten. Ihr eigener Speicher (Grafikspeicher,
GPU-Speicher, VRAM) entscheidet, wie groß ein Modell sein kann. Ein Modell, das nicht passt, legt
unter Umständen einen Teil in den Arbeitsspeicher, das ist langsamer.

## Hintergrunddienst

Der Teil von Inference Brain, der die Modelle betreibt und Apps antwortet (auch Daemon genannt). Er
läuft weiter, wenn das Fenster geschlossen ist. Das Fenster zeigt ihn nur an und schickt ihm die
Klicks.

## Kontext

Siehe [Gedächtnis (Kontext)](#gedächtnis-kontext).

## MoE (Mixture of Experts)

Eine Art Modell, die für jedes Wort nur einen Teil von sich („Experten“) nutzt. Solche Modelle
können sehr groß und trotzdem schnell sein; Engines wie Strata legen die Experten in den
Arbeitsspeicher.

## MTP

Multi-Token-Vorhersage: zusätzliche „Entwurfsschichten“ mancher Modelle, die die nächsten Tokens
vorausraten. Die Engine prüft jeden Vorschlag, die Antworten bleiben also gleich, kommen aber
schneller. Die Voreinstellungen „Ausgewogen“ und „Tempo“ nutzen das, wo das Modell es hat; „Schneller
machen (MTP nachladen)“ lädt die Entwurfsschichten eines Modells herunter, das welche hat.

## Quant

Eine kleinere Fassung eines Modells, bei der die Zahlen mit weniger Bits gespeichert sind. Namen wie
`Q8_0`, `Q4_K_M`, `IQ4_XS` oder `IQ3_S` sagen, wie: Je kleiner die Zahl, desto kleiner die Datei und
desto etwas schlechter die Antworten. Die App wählt den Quant, der zum PC passt.

## Reserve

Der Grafikspeicher, den die Engine für Windows und den Browser frei lässt, damit der Bildschirm
flüssig bleibt, während ein Modell die Karte füllt. Siehe
[Fehlerbehebung](troubleshooting.md#der-bildschirm-flackert-oder-ruckelt-während-ein-modell-läuft).

## Rolle

Ein Name für eine Aufgabe, etwa `coder`, der auf ein Modell (und auf Wunsch einen seiner Modi)
zeigt. Apps können die Rolle als Modellnamen senden. Einzurichten unter „Rollen“.

## Schlafen, aufwecken

Ein schlafendes Modell wurde entladen, damit die Grafikkarte frei ist; die nächste Anfrage weckt
(lädt) es wieder.

## Schlüssel

Das Geheimnis, das eine App mit jeder Anfrage sendet, damit Inference Brain antwortet (ein
API-Schlüssel). Er liegt in der Windows-Anmeldeinformationsverwaltung und steht auf „Start“.

## Token

Die Einheit, in der Modelle lesen und schreiben: im Deutschen etwas weniger als ein Wort.
Geschwindigkeiten stehen in Tokens pro Sekunde.

## Tokens pro Sekunde (t/s)

Wie schnell ein Modell seine Antwort schreibt („Antworttempo“, Dekodierung) oder den Prompt liest
(„Prompt“).

## Voreinstellung

Ein Bündel von Engine-Einstellungen auf der Seite eines Modells: „Qualität“, „Ausgewogen“,
„Tempo“.
