# Der Bildschirm „Engines“

„Engines“ (unter „Erweitert“ in der Seitenleiste) zeigt alle Engines an einem Ort: welche
installiert sind, welche Version die App installiert und welche Modelle sie nutzen. Eine Engine ist
das Programm, das ein Modell ausführt; [die Übersicht](overview.md#die-engines) sagt, wofür jede gut
ist.

![Der Bildschirm „Engines“](../../images/engines.png)

Engines werden einzeln installiert und nur auf Wunsch. Die Einrichtung installiert die, die sie
braucht.

Die Engines stehen in zwei Stufen. **llama.cpp, Strata und Edge0** sind der Kern: Sie werden mit
einem Modell per Knopf eingerichtet, gestartet und gemessen. **vLLM, FreeToken, PolyStrata und
NInfer** tragen das Etikett **„Vorschau“**: Sie laufen, sind aber weniger geprüft und brauchen meist
ein eigenes Modell. Ausgeblendet wird keine.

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

## Eine Engine installieren

1. Die Engine in der Liste anklicken. Rechts steht „… ist nicht installiert“.
2. **„Getestete Version installieren“** drücken. Ein Dialog zeigt Version, Downloadgröße, Herkunft
   und Voraussetzungen.
3. **„Installieren“** drücken. Der Fortschritt läuft durch „Lädt herunter“, „Wird geprüft“, „Wird
   entpackt“, „Wird getestet“ und „Fertig“.

Eine Installation lädt kein Modell. Bei einem Abbruch bleibt das Heruntergeladene erhalten, ein neuer
Versuch macht dort weiter. Manche Installationen sind groß: vLLM und FreeToken bringen unter Windows
ihr eigenes Python und eigene CUDA-Bibliotheken mit (mehrere Gigabyte).

Manche Engines brauchen eine unterstützte NVIDIA-Karte und einen passenden Treiber. Ist der Treiber
des PCs zu alt, lehnt die App die Installation ab und nennt den nötigen Treiber. Die Windows-Version
von NInfer braucht eine RTX 5090. Die CUDA-Variante von llama.cpp braucht unter Windows einen Treiber
ab 620; mit einem älteren installiert die App die Vulkan-Variante und sagt, dass ein neuerer Treiber
CUDA bringt. Eine früher installierte CUDA-Variante läuft weiter; nach dem Treiber-Update bietet die
Zeile „Auf die CUDA-Variante wechseln“ an.

## Eine vorhandene Engine übernehmen

Ist eine Engine schon installiert (etwa durch LM Studio oder von Hand), **„Vorhandene übernehmen“**
drücken und den Ordner der Engine wählen; Inference Brain findet das Serverprogramm darin. Nichts
wird kopiert, verschoben oder verändert; übernommene Dateien löscht Inference Brain nie.

## Aktualisieren, reparieren, zurücksetzen, entfernen

Das Menü der Zeile („Weitere Aktionen für …“) enthält:

- **Aktualisieren**: installiert eine neuere getestete Version. Die jetzige bleibt aufbewahrt, damit
  „Zurücksetzen“ sie wiederherstellen kann.
- **Reparieren**: installiert die getestete Version über eine kaputte.
- **Zurück auf …**: kehrt zu der Version zurück, die vor dem letzten Update aufbewahrt wurde.
- **Auf die … wechseln**: wechselt bei llama.cpp zwischen den Varianten (etwa CUDA und Vulkan).
- **Entfernen …**: entfernt die Engine. „Auch ihre Dateien löschen“ anhaken, um den Platz
  freizugeben. Eine Engine, die Modelle nutzen, lässt sich erst entfernen, wenn diese eine andere
  nutzen; ist ein anderer Build derselben Engine da, erledigt „Alle … auf … umziehen und entfernen“
  beides in einem Schritt.
- **Programmpfad kopieren**.

Ein Update von Strata behält die Modelle, die schon dafür eingerichtet sind: Die neue Version bereitet
ein Modell mit denselben Werkzeugen vor, deshalb wird nichts neu vorbereitet oder heruntergeladen. Die
gemessenen Geschwindigkeiten, die die Einrichtung für Strata-Modelle zeigt, stammen von der Version
davor (0.1.57), und die Einrichtung nennt diese Version daneben.

PolyStrata installiert die App unter Windows in der Version 0.1.45-poly.9. Ihre Entwickler haben die
Windows-Engine dieser Version gebaut, aber nicht unter Windows laufen lassen (denselben Quelltext haben
sie unter Linux geprüft); ihre Zeile sagt das. Sie lässt außerdem 30 % der Prozessoren anderen
Programmen, und wenn die Teile des Modells außerhalb der Grafikkarte nicht in den freien
Arbeitsspeicher passen, behält sie die meistgenutzten dort und liest den Rest von der SSD. Ein schon
vorhandenes PolyStrata 0.1.45-poly.7 läuft weiter, bis „Aktualisieren“ gedrückt wird, und „Zurück auf …“
kehrt zu ihm zurück.

vLLM installiert die App unter Windows in der Version 0.33.0, aus der Windows-Portierung von vLLM. Deren
Entwickler haben diese Version nur auf einer RTX 3090 getestet, nicht auf einer Karte der RTX-50-Serie;
ihre Zeile sagt das (0.29.0, die Version davor, hatte ein Tester auf einer RTX 5090 laufen lassen). Sie
bringt PyTorch 2.14 mit. Ein schon vorhandenes vLLM 0.29.0 läuft weiter, bis „Aktualisieren“ gedrückt
wird, und „Zurück auf …“ kehrt zu ihm zurück. Die Schritte für vLLM in WSL2 installieren die
Linux-Version von vLLM, die vorerst bei 0.29.0 bleibt.

## Neuere, ungetestete Versionen

Unter „Versionen“ erlaubt der Schalter **„Neuere, ungetestete Versionen anbieten“**, dass die App
neuere Versionen der Engines anbietet, die sie selbst installiert hat. Getestete Versionen bleiben
angepinnt; ein Angebot wird nie von selbst installiert.

## Wenn eine Engine kein Modell im Angebot hat

„Kein Modell im Angebot“ heißt: Für diese Engine hat Inference Brain auf diesem PC kein Modell zum
Herunterladen (zum Beispiel PolyStrata und NInfer). Ein Modell dafür wird unter „Modelle“ mit „Modell
hinzufügen“ selbst eingetragen: siehe [Modelle hinzufügen](adding-models.md).
