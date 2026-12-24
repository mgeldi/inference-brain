# Aktivität und Energie

## Aktivität

„Aktivität“ (unter „Erweitert“) zeigt, was das Modell in den letzten „5 Min.“, „1 Std.“ oder
„24 Std.“ getan hat:

- **Antworttempo** (Dekodierung, Hauptmodell): Tokens pro Sekunde im Mittel, die Spitze, das
  Prompt-Tempo und die Zahl der Anfragen. Das Diagramm läuft mit der Zeit weiter.
  „Liest den Prompt“ heißt, dass eine Anfrage begonnen hat und noch keine Antwort da ist, und „Jetzt“
  zeigt das Tempo der Antwort, die gerade geschrieben wird. Über das Diagramm ziehen
  zoomt; „Als Tabelle“ zeigt die Zahlen.
- **Energie**: was CPU und GPU in dieser Zeit verbraucht haben und was das zum eingetragenen
  Strompreis gekostet hat. Wo sich ein Teil nicht messen lässt, steht „Auf diesem PC nicht gemeldet“.
- **Anfragen**: je Adresse die laufenden, wartenden und seit dem Start gezählten Anfragen.
- **GPU-Ausleihen**: ob eine andere App die Grafikkarte geliehen hat, und frühere Ausleihen.
- **Ereignisse**: was geschehen ist, filterbar nach „Alle“, „Warnungen“ und „Fehler“. Zum Beispiel
  „Das Modell ist aus dem Schlaf zurück“, „Der Wechsel klappte nicht; das Modell bleibt, wie es
  ist“, „Die Adresse für Apps wechselte auf ein anderes Modell“.
- **Anfragen von Apps**: laufende Anfragen, offene Verbindungen, gestartete Anfragen der letzten
  Minute und Stunde, fehlgeschlagene und abgewiesene Anfragen (mit Grund: die Wechselregel, zu viele
  Wechsel, eine GPU-Ausleihe), Modellwechsel und Aufweckvorgänge.
- **Logs**: die Logzeilen des Hintergrunddienstes, mit Filter nach Quelle und Stufe, Suchfeld und
  „Live“. „Logs öffnen“ öffnet den Log-Ordner.

## Energie

„Energie“ (unter „Erweitert“) zeigt, was CPU und Grafikkarte verbraucht und was es gekostet hat, für
einen „Tag“, eine „Woche“, einen „Monat“, ein „Jahr“ oder einen eigenen Zeitraum („Von – bis“), und welches Modell
wie viel verbraucht hat. Für die Kosten braucht es einen Strompreis: einzutragen unter
Einstellungen, „Energie“ („Preis eintragen“), oder im letzten Schritt der Einrichtung. Solange der
Hintergrunddienst nicht läuft, wird nichts gemessen.
