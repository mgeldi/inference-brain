# Der Bildschirm „Modelle“

„Modelle“ listet die Modelle auf diesem PC, jedes mit einem Urteil, ob es passt, und darunter die
Modelle, die zu diesem PC passen würden.

![Der Bildschirm „Modelle“ mit zwei installierten Modellen und Vorschlägen](../../images/models.png)

## Die Liste

Oben: „Modell hinzufügen“ ([Modelle hinzufügen](adding-models.md)), ein Filter („Alle“,
„Startbereit“, „Braucht Aufmerksamkeit“, „Archiv“), ein Suchfeld („Name, Schlüssel, Repo“), die
Sortierung und die Ansicht („Karten“ oder „Liste“). Die Zeile „Bewertet für eine Grafikkarte mit …
und … Arbeitsspeicher“ sagt, für welche Hardware die Urteile gelten.

Jedes Modell zeigt Name, Größe, Engine, Gedächtnis (Kontext), das Etikett „Bilder“, wenn es Bilder
liest (siehe [Bilder verstehen](model-page.md#bilder-verstehen-vision)), und einen **Balken**: den Teil auf der
Grafikkarte, den Teil im Arbeitsspeicher (langsamer) und den Teil, der nicht passt. Alle Balken
haben denselben Maßstab, mit einer Marke an der Grenze der Karte. Die Legende unter den Karten
erklärt die Farben.

### Die Urteile

| Urteil | Bedeutung | Was tun |
| --- | --- | --- |
| Passt auf die Grafikkarte | Das ganze Modell samt Gedächtnis passt auf die Karte. | Nichts. |
| Nutzt auch Arbeitsspeicher | Ein Teil des Modells kommt in den Arbeitsspeicher. Es läuft, aber langsamer. | Bei großen MoE-Modellen normal; sonst auf seiner Seite das Gedächtnis senken. |
| Passt nicht · … zu viel | Mit seinen jetzigen Einstellungen braucht das Modell mehr Speicher, als dieser PC ihm geben kann. | Auf der Seite des Modells das Gedächtnis (Kontext) senken, einen Teil in den Arbeitsspeicher legen, wenn die Engine das kann, oder eine kleinere Variante wählen. |
| Engine fehlt: … nicht installiert | Die Engine für dieses Modell ist nicht auf dem PC. | „… einrichten“ öffnet „Engines“. |
| Nicht auf diesem PC | Die Modelldatei ist nicht da (verschoben oder gelöscht). | Im Menü „Datei wählen…“, oder die Karte entfernen. |
| Die Modelldatei ist beschädigt oder kein Modell | Die Datei lässt sich nicht als Modell lesen. | Neu herunterladen oder die Karte entfernen. |
| Noch nicht bewertet | Der Hintergrunddienst hat es noch nicht berechnet. | Einen Moment warten. |

„Reserve für Bildschirm und Browser: … MiB angegeben, die Einrichtung nimmt … MiB.“ erscheint bei
einem Strata-Modell, das Windows weniger Grafikspeicher frei lässt, als die Einrichtung es täte. Es
startet trotzdem; siehe
[Fehlerbehebung](troubleshooting.md#der-bildschirm-flackert-oder-ruckelt-während-ein-modell-läuft).

Eine leise Zeile wie „⌀ 120 t/s Antwort · 98 t/s Prompt · 4 Sitzungen“ ist das mittlere Tempo, das
dieser PC für das Modell gemessen hat; bis es gelaufen ist: „Noch nicht gemessen“.

### Die Knöpfe

- **Laden** startet das Modell, wenn keins läuft; **Wechseln** ersetzt das laufende Modell durch
  dieses.
- Ein Klick auf die Karte öffnet [die Seite des Modells](model-page.md).
- Das Menü („Weitere Aktionen für …“) enthält:
  - **Als Standard setzen**: das Modell, das lädt, wenn noch keins gewählt wurde.
  - **Schneller machen (MTP nachladen · …)**: lädt die Entwurfsschichten eines Modells herunter, das
    welche hat (siehe [Glossar](glossary.md#mtp)).
  - **Entfernen…**: nimmt das Modell aus der Liste. Die Datei bleibt auf dem PC, außer „Modelldatei
    auch löschen“ ist angehakt; der Dialog sagt dann „Sein Bildleser wird mit gelöscht, es sei denn,
    ein anderes Modell nutzt ihn ebenfalls.“ Ein geladenes Modell muss erst entladen werden.
  - **Archivieren…**: behält die Karte als Referenz (Einstellungen, Tempoverlauf) und löscht die
    Dateien des Modells, auch den für die Engine vorbereiteten Ordner (bei Strata). Eine archivierte Karte kommt mit „Erneut herunterladen“ oder „Datei
    wählen…“ zurück.

Wird ein Start abgelehnt, sagt ein Kasten „… ließ sich nicht laden“ warum, zum Beispiel dass die
Engine fehlt („Engine einrichten“) oder die Datei weg ist.

## Passend für diesen PC

Unter der Liste zeigt „Passend für diesen PC“ die empfohlenen Modelle und die getesteten Vorschläge
für diesen PC, jeweils mit Größe und Passform:

- **Einrichten**: dieselbe Einrichtung mit einem Knopf wie beim [ersten Start](first-start.md):
  Engine, Download, Start.
- **Herunterladen**: ein getestetes Modell von Hugging Face herunterladen.
- **Öffnen**: das Modell ist schon da; öffnet seine Seite und sein Rezept.
- **Fortsetzen**: eine Einrichtung oder ein Download, der beim Beenden der App unterbrochen wurde,
  macht mit den schon vorhandenen Dateien weiter.
- **Alle Modelle durchsuchen**: öffnet die Suche bei Hugging Face.

## Downloads

Laufende Downloads zeigen ihren Fortschritt auf der Karte („Lädt herunter … von …“, „Download
abbrechen“). Ein Download, den das Beenden der App unterbrochen hat, erscheint als „Unterbrochener
Download“ mit **„Fortsetzen“** (macht dort weiter) und **„Verwerfen“** (löscht die Teildatei).
