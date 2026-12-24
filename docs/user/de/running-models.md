# Laden, stoppen, wechseln, schlafen und aufwecken

Eine Grafikkarte führt ein Modell auf einmal aus. Diese Seite zeigt, wie man es startet, stoppt und
wechselt, und was die Speicherangaben bedeuten.

## Ein Modell starten (laden)

- **Modelle**: „Laden“ auf der Karte eines Modells, wenn keins läuft.
- **Start**: „Modell starten“ im Kopf.
- **Die Seite eines Modells**: „Starten“.
- **Das Symbol im Infobereich**: „Modell starten“ oder ein Modell unter „Modell“.
- **Eine App**: Die erste Anfrage kann ein schlafendes oder entladenes Modell starten. Mit
  `route` kann die Anfrage auch ein anderes Modell starten, indem sie es nennt.

Laden dauert je nach Größe des Modells und seinem Platz einige Sekunden bis einige Minuten. Der
Zustand zeigt „Lädt“, dann „Bereit“.

Stellt die Speicherprüfung vor dem Start fest, dass das Modell nicht passt, öffnet sich stattdessen
ein Dialog: siehe [Fehlerbehebung](troubleshooting.md#ein-modell-passt-nicht).

## Ein Modell stoppen (entladen)

- **Start**: „Weitere Aktionen“, „Modell stoppen“.
- **Die Seite eines Modells**: „Entladen“.
- **Das Menü des Symbols**: „Modell stoppen“.

Stoppen gibt die Grafikkarte frei. Bei der nächsten Anfrage kann Inference Brain das Modell frisch
laden. Ist in den Einstellungen ein „Ersatzmodell“ gesetzt, bietet „Weitere Aktionen“ auf „Start“
auch „Zum Ersatzmodell wechseln“ an.

Am schnellsten geht es unten in der Seitenleiste mit **„Entladen“**.

## Pausieren: nichts mehr laden

Soll die Grafikkarte frei bleiben, drücke unten in der Seitenleiste **„Pause“** oder hake
**„Modellladen pausieren“** im Menü des Symbols an. Beides ist derselbe Schalter: Das geladene Modell
wird entladen, und Starten, Aufwecken und Wechseln sind gesperrt, bis du ihn wieder ausschaltest.
Eine laufende Antwort bricht dabei ab. Die Pause endet auch, wenn der Hintergrunddienst neu startet.

Fragt während der Pause ein Programm nach einem Modell, wird es abgewiesen, und eine Benachrichtigung
nennt das Programm, so wie es sich selbst nennt. Höchstens alle fünf Minuten kommt eine neue.

## Zu einem anderen Modell wechseln

- **Modelle**: „Wechseln“ auf der Karte des Modells.
- **Start**: „Modell wechseln“.
- **Die Seite eines Modells**: „Zu diesem Modell wechseln“.
- **Eine App**: Mit `route` wechselt eine Anfrage, die ein anderes Modell nennt, zu diesem Modell.

Ein Wechsel lässt laufende Antworten zu Ende laufen, stoppt die alte Engine, startet die neue und
beantwortet dann die Anfrage. Das dauert einige zehn Sekunden; Apps, die in jeder Anfrage ein anderes
Modell nennen, sind darum ungünstig. Ein paar Grenzen verhindern ständiges Hin und Her: Ein Modell,
das vor weniger als 30 Sekunden bereit wurde und arbeitet, wird nicht weggewechselt, und pro Minute
starten höchstens 6 Wechsel. Eine App bekommt dann die Antwort, zu warten und es erneut zu versuchen.

## Schlafen und aufwecken

Ein schlafendes Modell wurde entladen, damit die Grafikkarte frei ist, aber Inference Brain merkt es
sich: Die nächste Anfrage **weckt** es, das dauert so lange wie ein Laden. „Modell aufwecken“ auf
„Start“ (oder „Modell wecken“ im Menü des Symbols) weckt es von Hand.

Ein Modell schläft:

- wenn **„Bei Leerlauf schlafen legen“** unter Einstellungen, „Schlaf und Gedächtnis“, eingeschaltet
  ist, nach der dort eingestellten Leerlaufzeit (in einer neuen Installation aus);
- wenn Windows startet und Inference Brain beim Anmelden startet: Das Modell wartet schlafend und
  lädt bei der ersten Anfrage (außer „Letztes Modell sofort laden“ ist eingeschaltet);
- solange eine andere App die **Grafikkarte geliehen** hat (Zustand „GPU verliehen“). Das Modell
  kommt von selbst zurück, wenn die Ausleihe endet; „GPU zurückholen“ beendet sie sofort.

Ist **„Gedächtnis beim Wechsel sichern“** eingeschaltet, wird das Gespräch vor dem Schlafen, einem
Wechsel oder einer Ausleihe gesichert und danach zurückgeholt („Holt Gedächtnis zurück“); das Modell
macht dann weiter, ohne das ganze Gespräch neu zu lesen. Das geht mit llama.cpp und Strata. Andere
Engines fangen neu an.

Beim **Beenden** von Inference Brain wird zuerst das Gedächtnis des Modells gesichert, wo die Engine
das kann; das kann einige Minuten dauern. „Sofort beenden“ beendet alles sofort; was noch nicht
gesichert ist, geht verloren.

## Was die Speicherbalken zeigen

Inference Brain zeigt Speicher an vier Stellen. Sie beantworten verschiedene Fragen:

| Wo | Was es zeigt |
| --- | --- |
| Seitenleiste, unten | Die ganze Grafikkarte (GPU) und den Arbeitsspeicher (RAM) im Moment. „Knapp: nur noch … frei“ warnt, dass wenig übrig ist. |
| Start, Karte „Speicher“ | Dasselbe, aufgeteilt: den Anteil des geladenen Modells („Modell“), „Andere Apps“ und während einer Ausleihe den verliehenen Teil; den Teil des Modells im Arbeitsspeicher; was von der Platte gelesen wird; und wie viel vom Gedächtnis (Kontext) des Modells das Gespräch füllt („Gedächtnis belegt“). |
| Modelle, der Balken jedes Modells | Eine Schätzung vor dem Start: wie viel dieses Modells bei seinem eingestellten Gedächtnis auf der Karte läge, im Arbeitsspeicher oder nicht passen würde. Alle Balken haben denselben Maßstab; die Marke ist die Grenze der Karte. |
| Seite eines Modells, Schätzung „Speicher“ | Dieselbe Schätzung im Detail (Modell, Gedächtnis, Engine, andere Programme), mit „Auswege“, wenn es nicht passt. |

Zwei Wörter auseinanderhalten:

- **Grafikspeicher** (GPU-Speicher, VRAM) und **Arbeitsspeicher** (RAM) sind Hardware.
- **Gedächtnis (Kontext)** auf der Seite eines Modells ist, wie viel Text das Modell im Blick behält.
  Mehr davon braucht mehr Grafikspeicher.

Der Anteil des Modells zählt, was die Engine belegt: ihre Gewichte, ihren Kontext-Cache und die
Engine selbst. Unter Windows meldet der Treiber das nicht je Programm; Inference Brain misst darum,
wie viel freien Speicher das Laden gekostet hat, abgeglichen mit der eigenen Schätzung.

Die Angaben unter „Modelle“ und auf der Modellseite sind **Schätzungen**. Die auf „Start“ sind
**gemessen**. Weichen sie ab, stimmen die gemessenen.
