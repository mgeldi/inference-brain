# Der erste Start: die Einrichtung

Beim ersten Start öffnet das Fenster die **Einrichtung**. Sie prüft den PC, empfiehlt ein Modell mit
passender Engine, installiert beides und startet das Modell. Am Ende stehen die drei Werte bereit,
die eine App braucht. Mit „Später einrichten“ oben lässt sich die Einrichtung jederzeit verlassen;
„Einrichtung starten“ auf dem Startbildschirm führt zurück.

Die Einrichtung hat sieben Schritte. Der übliche Weg nutzt vier davon; die Schritte „Engine“,
„Modell“ und „Gedächtnis und Tempo“ tragen den Hinweis „Nur bei „Selbst wählen““.

| Schritt | Wofür |
| --- | --- |
| PC prüfen | Grafikkarte, Speicher, Treiber |
| Empfehlung | Modell und Engine zusammen |
| Engine | Das Programm, das Modelle ausführt (nur bei „Selbst wählen“) |
| Modell | Passend zur Grafikkarte (nur bei „Selbst wählen“) |
| Gedächtnis und Tempo | Später änderbar (nur bei „Selbst wählen“) |
| Laden | Herunterladen und starten |
| Fertig | Adresse für Apps |

## Schritt 1: PC prüfen

„Ein Blick auf diesen PC“ zeigt, was die Prüfung gefunden hat: Grafikkarte, Treiber,
Arbeitsspeicher und WSL2 (nur für manche Engines nötig). Ohne Grafikkarte sagt der Schritt, dass
Modelle auf dem Prozessor liefen, deutlich langsamer.

Unter „Installationen anderer Programme“ steht, was die Einrichtung von LM Studio, dem
Hugging-Face-Zwischenspeicher oder einem vorhandenen `llama-server` gefunden hat. Diese Dateien
bleiben, wo sie sind, und werden nicht kopiert; im Schritt „Modell“ lassen sie sich auswählen.

Hat die Einrichtung schon eine Empfehlung für den PC, öffnet das Fenster direkt Schritt 2, mit einer
kurzen Zeile zum PC oben („Details zum PC“ zeigt den Rest).

## Schritt 2: Die Empfehlung

![Die Empfehlung für diesen PC](../../images/setup-recommendation.png)

„Empfehlung für diesen PC“ zeigt einen Favoriten und bis zu drei Alternativen. Unter „Vor allem
für“ wählen, wofür das Modell hauptsächlich dient: „Alltag“ oder „Programmieren“.

Jeder Vorschlag hat eine Rolle:

- **Empfohlen**: der Favorit. Die Zeile „Warum“ sagt, warum: die besten Antworten bei angenehmem
  Tempo, die auf den PC passen; die besten Antworten, die passen, aber langsam kommen; oder das
  einzige Modell, das passt.
- **Bessere Antworten**, **Schneller**, **Längeres Gedächtnis**, **Kleinerer Download**, **Passt
  auch gut**: Alternativen, jede mit ihrem Grund.
- **Von Hand einrichten**: ein Paar, das die Einrichtung nicht selbst installieren kann (etwa eine
  Engine, die ein vorbereitetes Modell braucht). Es hat keinen Knopf; „Selbst wählen“ führt dorthin.

Unter „Weitere Engines“ steht ein Vorschlag je Engine.

Der letzte Eintrag der Liste heißt **„Keins davon – ich richte es selbst ein“**. Ist er gewählt,
heißt der Knopf **„Weiter zu Engines“** und führt denselben Weg wie „Selbst wählen“: Engine und
Modell selbst wählen, auch ein eigenes Modell.

Unter der Liste steht, wie viele Modelle aus welchem Grund fehlen, etwa „2 Modelle der Liste
brauchen mehr Speicher, als dieser PC hat.“ Diese Modelle stehen unter „Selbst wählen“ bei ihrer
Engine, mit einer Warnung (siehe unten).

### Was die Angaben bedeuten

| Angabe | Was sie sagt |
| --- | --- |
| Antworten | Wie gut die Antworten sind, nach der Einschätzung des Maintainers: Einfach, Gut, Stark, Sehr stark. |
| Antworttempo | Wie schnell die Antwort geschrieben wird, in Tokens pro Sekunde (ein Token ist etwas weniger als ein Wort). Siehe unten. |
| Grundlage | Worauf das Tempo beruht: „Gemessen auf gleicher Hardware“, „Empfehlung des Maintainers“ oder „Geschätzt“. Für eine Grafikkarte mit 24 GB und etwa 48 GB Arbeitsspeicher ist noch nichts gemessen; die Reihenfolge dort (Swift IQ2_XS vorn, IQ3_XXS als „Bessere Antworten“) steht als „Geschätzt“. |
| Gedächtnis (Kontext) | Wie viel Text das Modell im Blick behält, in Tokens. „von … gesenkt, damit es passt“ heißt: Die Einrichtung hat weniger gewählt, damit es auf die Karte passt. |
| Läuft auf | „Grafikkarte · X von Y“, wenn es auf die Karte passt; „X GB Grafikkarte · Y GB Arbeitsspeicher“, wenn ein Teil im Arbeitsspeicher liegt (die Experten eines großen Modells oder der Anteil, den ein Basalt-Pack ab 4 GB dort festhält); „Prozessor · X von Y Arbeitsspeicher“, wenn es auf dem Prozessor läuft. „Sparmodus für den Arbeitsspeicher“ heißt: Ein Teil des Modells wird beim Antworten von der SSD gelesen, was es bremsen kann. |
| Download | Die Größe der Dateien, die noch heruntergeladen werden müssen. „Keiner · das Modell ist schon auf diesem PC“, wenn es schon da ist. |
| Bilder | Nur bei einem Modell, das Bilder lesen kann. „Liest Bilder (Vision) · Bildleser …, im Download“ heißt: Die Einrichtung schaltet Bilder ein und lädt den Bildleser mit dem Modell; „… Bildleser schon auf diesem PC“ heißt: Er ist schon da. „Zunächst aus · …“ sagt, warum nicht: Mit dem Bildleser sänke das Gedächtnis von … auf …, er passt auf diesem PC nicht neben das Modell, oder auf dem Datenträger fehlt der Platz dafür. Bilder lassen sich dann auf der Modellseite einschalten. Ein Vorschlag mit eingeschalteten Bildern trägt das Etikett „Bilder“. Der Bildleser von Edge0 läuft auf dem Prozessor und braucht nichts von der Karte und nichts vom Speicher, den das Modell braucht; darum schaltet die Einrichtung bei einem Edge0-Vorschlag auf jedem PC die Bilder ein, und nur ein Datenträger ohne Platz für den Bildleser lässt sie aus. |
| Engine | Die Engine und ob sie sich selbst installiert oder schon installiert ist. |
| Lizenz | Die Lizenz, die der Autor des Modells angibt. Vor der Nutzung lesen. |

### Geschätzt oder gemessen: die Tempo-Angaben

- **„Schnell · geschätzt“, „Flüssig · geschätzt“, „Langsam · geschätzt“**: Niemand hat dieses
  Modell auf vergleichbarer Hardware gemessen. Die Einrichtung schätzt die Klasse aus der Größe des
  Modells, der Karte und dem Arbeitsspeicher. Eine Schätzung, kein Versprechen.
- **„N Tokens/s · gemessen auf gleicher Hardware“**: Das Modell wurde auf einem PC mit derselben
  Karte und derselben Speicherklasse gemessen. Der Wert ist echt gemessen, der eigene PC kann
  trotzdem abweichen.
- **„N Tokens/s · Messung: …“ oder „Vergleichsmessung“**: auf einem anderen PC gemessen, zum
  Vergleich gezeigt.
- Nachdem ein Modell eine Weile auf diesem PC lief (mindestens drei Sitzungen und 2000 erzeugte
  Tokens), zeigen Einrichtung und Modellliste das Tempo, das **dieser PC** gemessen hat.

Darf Windows die Auslagerungsdatei für ein Modell nicht weit genug vergrößern, trägt der Vorschlag
den Hinweis „Auslagerungsdatei zu klein.“ mit dem, was hilft: die Auslagerungsdatei in den
Windows-Einstellungen auf „automatisch verwalten“ stellen oder eine kleinere Variante wählen.

### Einrichten und starten

**„Einrichten und starten“** drücken. Die Einrichtung installiert die Engine, lädt das Modell
herunter, prüft es und startet es, in dieser Reihenfolge.

![Die Einrichtung lädt das Modell herunter und prüft es](../../images/setup-progress.png)

- Das Fenster darf geschlossen werden: Die Einrichtung läuft im Infobereich weiter.
- **„Einrichtung abbrechen“** löscht nur, was neu heruntergeladen wurde. Dateien, die schon auf dem
  PC lagen, und die Engine bleiben.
- Schlägt ein Teil fehl, sagt die Einrichtung welcher. **„Erneut versuchen“** macht dort weiter, wo
  es stehen blieb; was fertig ist, bleibt.
- Ließ sich der Bildleser nicht laden, ist das Modell trotzdem bereit: Die Einrichtung sagt „Das
  Modell ist bereit. Der Bildleser ließ sich nicht laden; „Bilder verstehen“ auf der Modellseite
  versucht es erneut.“ und zeigt die Meldung des Werkzeugs. Dasselbe sagt sie, wenn die Bilder am
  Ende doch aus blieben, weil auf dem Datenträger nach dem Modell kein Platz mehr für den Bildleser
  war. Ließen sich auch die Entwurfsschichten (MTP) nicht einrichten, sagt die Einrichtung beides,
  jeweils mit der Meldung des Werkzeugs.
- Hält die Speicherprüfung den Start an, weil das Modell nicht passt, heißt der Knopf
  **„Gedächtnis senken“**: Er führt zum Schritt „Gedächtnis und Tempo“, wo sich ein kleineres
  Gedächtnis (Kontext) wählen lässt.
- Wird die App während eines Downloads beendet, bleibt der bisher geladene Teil. „Fortsetzen“ unter
  Modelle, „Passend für diesen PC“, macht dort weiter.

Ist alles fertig, führt „Weiter“ zum letzten Schritt.

## „Selbst wählen“: die eigene Wahl

Mit „Selbst wählen“ lassen sich Engine und Modell selbst aussuchen. Das ist der Weg für eine
bestimmte Engine, eine schon vorhandene Modelldatei oder ein Modell von Hugging Face.

### Engine

„Engine wählen“ listet alle Engines, die beste für diesen PC zuerst, jede mit einer Zeile „Warum“
und „Hinweis“. Engines, die hier nicht laufen, stehen unter „Auf diesem PC nicht verfügbar“ mit dem
Grund. Eine wählen und **„Installieren und weiter“** drücken, oder „Weiter“, wenn sie schon
installiert ist.

Bei „Lädt herunter“ siehst du die bereits übertragenen Daten. Ist die Gesamtgröße bekannt,
zeigt der Balken den Anteil des Downloads. Sobald die App das Übertragungstempo messen kann,
zeigt sie die Geschwindigkeit und bei bekannter Größe die voraussichtliche Restzeit für den
Download. „Prüfsumme wird geprüft“, „Wird entpackt“ und „Wird getestet“ zeigen die Arbeit auf
dem PC. Bei Engines mit mehreren Archiven kann danach der nächste Download beginnen.

Auf einem PC mit einer RTX 4090 als einziger Grafikkarte lässt sich Basalt auch dann nicht
auswählen, wenn bereits ein Engine-Ordner vorhanden ist. Der Assistent bietet dafür keine
Ordnerauswahl an.

Liegt eine Engine schon auf dem PC (etwa das llama.cpp von LM Studio), lässt sie sich stattdessen
nutzen: „Den gefundenen llama-server verwenden“ oder „Vorhandene Installation übernehmen“. Nichts
wird kopiert oder verschoben.

### Modell

„Modell wählen“ zeigt unter „Für … auf diesem PC angeboten“ die Modelle, die die Einrichtung für
diese Engine herunterladen kann. Die Balken zeigen, wie viel eines Modells auf die Grafikkarte
passt. Die Angaben:

| Angabe | Bedeutung |
| --- | --- |
| Passt wie gemessen | Passt mit dem gemessenen Gedächtnis (Kontext) auf die Karte. |
| Passt mit … Gedächtnis | Passt, wenn das Gedächtnis auf diese Größe gestellt wird. |
| Nutzt auch Arbeitsspeicher | Ein Teil des Modells kommt in den Arbeitsspeicher; es läuft, aber langsamer. |
| Braucht den Build … | Das Modell braucht eine besondere Variante der Engine. |
| Passform noch nicht berechnet | Die Größe ist noch nicht bekannt. |

Modelle dieser Engine, die auf diesen PC wahrscheinlich nicht passen, stehen nach den passenden,
mit einer kurzen Warnung und den Zahlen, etwa „Passt wahrscheinlich nicht: braucht 73 GB
Arbeitsspeicher, dieser PC hat 47 GB“. Sie werden nie empfohlen. „Einrichten“ fragt einmal nach;
**„Trotzdem einrichten“** richtet sie ein, „Abbrechen“ lässt es. Ein solches Modell kann beim Laden
scheitern oder sehr langsam sein.

Darunter lässt sich ein vorhandenes Modell nehmen („Eine Datei, die schon da ist“). Die Auswahl
fragt nach dem, was die gewählte Engine liest: eine GGUF-Datei, eine `.ninfer`-Datei, eine
`.basalt`-Datei oder ein Modellordner; der Knopf heißt **„Datei wählen“**, bei Engines, die Ordner
lesen, „Ordner wählen“. Oder mit **„Bei Hugging Face suchen“** eines finden. Dann **„Dieses Modell
nehmen“** drücken.

**Ein eigenes Modell für Strata.** Strata startet nur Modelle, die für Strata vorbereitet (gepackt)
sind. Eine eigene GGUF-Datei bereitet Inference Brain beim Hinzufügen vor; das dauert bei den
GSQ-RCO-Dateien von ISTA-DASLab und Swift 1.5 einige Sekunden, bei anderen Dateien (etwa denen von
Unsloth) einige Minuten. Strata führt nur Qwen3.8-Flash-Next-Modelle aus (das Original, Swift 1.5,
den Coder und die Dateien von Unsloth). Eine andere Datei, auch Qwen3.6-35B-A3B, lehnt das
Hinzufügen ab und sagt warum; sie läuft mit llama.cpp.

Kann die gewählte Engine die Datei so nicht lesen, sagt der Schritt das; dann zurückgehen und
llama.cpp wählen oder [Modelle hinzufügen](adding-models.md) lesen.

### Gedächtnis und Tempo

Zwei Einstellungen reichen für den Anfang; beide lassen sich später auf der Seite des Modells ändern:

- **Gedächtnis (Kontext)**: wie viel Text das Modell im Blick behält. Mehr Gedächtnis braucht mehr
  Grafikspeicher. Der Regler hat die Stufen „Chat“, „Bericht“ und „Buch“.
- **Voreinstellung**: „Qualität“, „Ausgewogen“ oder „Tempo“ (siehe
  [die Seite eines Modells](model-page.md)).

Die Schätzung daneben zeigt, ob es auf die Karte passt. **„Einrichten“** drücken.

## Laden

„Wird eingerichtet“ zeigt Engine, Download und Start. Das dauert einige Minuten. Das Fenster darf
geschlossen werden, oder „Im Hintergrund weiter“ drücken; Adresse und Schlüssel stehen schon fest,
Apps lassen sich also schon einrichten.

## Fertig

Der letzte Schritt zeigt die drei Werte, die eine App braucht: **Adresse**, **Modell** und
**Schlüssel**, jeweils mit Kopierknopf, und „Testen“, das eine kurze Nachricht schickt. Wie man
sie nutzt, steht unter [eine App verbinden](connect-apps.md).

Der Schritt fragt außerdem nach dem Strompreis (für spätere Kostenangaben; „Später“ überspringt
ihn) und meldet, dass Inference Brain ab jetzt mit Windows startet. **„Zur Übersicht“** öffnet den
Startbildschirm.

Weiter: [der Startbildschirm](home.md).
