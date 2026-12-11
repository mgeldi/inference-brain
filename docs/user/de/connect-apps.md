# Eine App verbinden

Jede App, die mit einem „OpenAI-kompatiblen“ Server sprechen kann, kann die Modelle in Inference
Brain nutzen: Chat-Apps, Editor-Plugins, Coding-Agenten, eigene Skripte. Sie braucht drei Werte.

## Die drei Werte

Sie stehen auf **Start** in der Karte „Verbinden“ und unter Einstellungen, „Verbindung“ und „API“.

| Wert | Beispiel | Wo kopieren |
| --- | --- | --- |
| Adresse (Basis-URL) | `http://127.0.0.1:8081/v1` | Start: „Adresse kopieren“ |
| Schlüssel (API-Schlüssel) | ein langer Zufallstext | Start: „Schlüssel anzeigen“ / „Schlüssel kopieren“ |
| Modell | `strata-swift-1-5-iq3-s` | Start: „Modellnamen kopieren“ |

In der App einen Anbieter suchen, der „OpenAI-compatible“, „Custom OpenAI“ oder ähnlich heißt, und
eintragen:

- **Base URL / API base / Endpoint**: die Adresse, mit `/v1`, mit `http://` (nicht `https://`).
- **API key**: den Schlüssel.
- **Model**: den Modellnamen.

Adresse und Schlüssel bleiben gleich, wenn das Modell wechselt und wenn Inference Brain neu startet.
Der Schlüssel ändert sich nur mit „Neu erzeugen …“ unter Einstellungen, „Verbindung“.

Den Schlüssel wie ein Passwort behandeln: nicht in Chats, Screenshots oder geteilte Dateien
kopieren. Auch ein Terminal kann ihn ausgeben: in PowerShell
`& "$env:LOCALAPPDATA\Inference Brain\ib.exe" gateway token`.

## Modellnamen

Eine App nennt in jeder Anfrage das gewünschte Modell. Inference Brain nimmt an:

- den **Schlüssel** des Modells, also den Namen unter „Modell“ auf „Start“ (zum Beispiel
  `strata-swift-1-5-iq3-s`);
- seine weiteren Namen: „+N“ neben dem Modellnamen listet sie (mit der Maus darüberfahren);
- einen **Rollennamen** aus „Rollen“ (zum Beispiel `coder`), der auf ein Modell zeigt.

Sendet die App **keinen Modellnamen**, antwortet das laufende oder zum Aufwecken vorgemerkte Modell.
Die Standardeinstellung `route` wechselt zu einem anderen genannten Modell und gibt bei unbekannten
Namen die Modellliste zurück. Mit `fixed` werden Anfragen für andere Modelle abgewiesen. Mit
`loaded` antwortet das laufende oder vorgemerkte Modell auf jeden Namen. Die Spalte
**„Bei einer Anfrage“** unter **„Rollen“** zeigt, was die aktive Einstellung für die Rolle bedeutet
und ob sie ein Modell starten kann. Zur Ladepause siehe [Modelle laufen lassen](running-models.md).

Apps, die die Modellliste lesen (`GET /v1/models`), sehen jedes Modell mit Namen, ob es geladen ist
(`loaded`), und sein Gedächtnis in Tokens (`context_length`).

## Ausprobieren

**In der App selbst:** Start, „Testnachricht“, „Testen“.

**In PowerShell** (Windows), mit dem Schlüssel zuerst in einer Variablen:

```powershell
$env:IB_KEY = & "$env:LOCALAPPDATA\Inference Brain\ib.exe" gateway token
Invoke-RestMethod -Method Post -Uri 'http://127.0.0.1:8081/v1/chat/completions' `
  -Headers @{ Authorization = "Bearer $env:IB_KEY" } `
  -ContentType 'application/json' `
  -Body '{"model":"strata-swift-1-5-iq3-s","messages":[{"role":"user","content":"Hallo"}]}'
```

**Mit curl** (Linux, macOS oder `curl.exe` unter Windows):

```bash
curl -sS http://127.0.0.1:8081/v1/chat/completions \
  -H "Authorization: Bearer $IB_KEY" \
  -H 'Content-Type: application/json' \
  -d '{"model":"strata-swift-1-5-iq3-s","messages":[{"role":"user","content":"Hallo"}]}'
```

**In Python** mit dem Paket `openai`:

```python
import os
from openai import OpenAI

client = OpenAI(base_url="http://127.0.0.1:8081/v1", api_key=os.environ["IB_KEY"])
answer = client.chat.completions.create(
    model="strata-swift-1-5-iq3-s",
    messages=[{"role": "user", "content": "Hallo"}],
)
print(answer.choices[0].message.content)
```

Den Modellnamen durch den eigenen ersetzen. Einstellungen, „API“, enthält unter „Kopieren und
ausführen“ dieselben Beispiele mit der eigenen Adresse und dem eigenen Modell, fertig zum Kopieren,
schon in der Ansicht „Einfach“.

## Gut zu wissen

- **Die erste Antwort kann dauern.** Schläft das Modell oder läuft ein anderes, wartet die erste
  Anfrage auf das Laden: einige zehn Sekunden, bei sehr großen Modellen einige Minuten. Die
  Zeitgrenze der App großzügig einstellen.
- **Was über den Chat hinaus geht, hängt von der Engine ab.** Chat-Anfragen funktionieren mit jeder
  Engine. Werkzeugaufrufe (Tool Calling), Bilder und weitere Routen hängen von Engine und Modell ab.
- **Ein Bild braucht ein Modell, das Bilder liest.** Ob ein Modell das tut, steht als `vision` in der
  Modellliste: `true` bei einem Modell, das Bilder liest, `false` bei einem, das sie nicht liest, und
  `null`, wo die Engine anhand des Modells entscheidet. Ein Bild an ein Modell mit `false` wird nicht
  weitergeleitet: Inference Brain beantwortet es mit einem eigenen Fehler, und dafür wird kein anderes
  Modell gestartet. Siehe
  [Eine App schickt ein Bild und bekommt einen Fehler](troubleshooting.md#eine-app-schickt-ein-bild-und-bekommt-einen-fehler).
- **Nur dieser PC.** Standardmäßig erreichen nur Programme auf diesem PC die Adresse. Erreichbarkeit
  von anderen Geräten im Netz ist eine Experten-Einstellung (Einstellungen, „Verbindung“, „Im
  Heimnetz erreichbar“ sagt, wie sie gesetzt ist).
- **Fehler, die „warten“ sagen** (das Modell wechselt, die Grafikkarte ist verliehen), nennen eine
  Wartezeit; gute Apps versuchen es dann selbst erneut. Ein Fehler, dass das Modell gestoppt wurde,
  heißt: Jemand hat es gestoppt; in Inference Brain ein Modell starten.

## Mehr

- [OpenAI-compatible chat clients](../../integrations/openai-clients.md) (englisch): die vollständigen
  Regeln für einen Client.
- [Agent harnesses](../../integrations/agent-harnesses.md) (englisch): Werkzeuge, die mehrere Modelle
  nutzen.
- [For agents](../../integrations/for-agents.md) (englisch): eine Seite für KI-Coding-Agenten, die
  Inference Brain als Modellanbieter nutzen.
