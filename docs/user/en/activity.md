# Activity and Energy

## Activity

"Activity" (under "Advanced") shows what the model did over the last "5 min", "1 h" or "24 h":

- **Answer speed** (decoding, main model): tokens per second on average, the peak, the prompt
  speed and the number of requests. The chart runs on with the time.
  "Reading the prompt" says that a request has begun and has no answer yet, and "Now" shows the
  speed of the answer that is being written. Drag over the chart to zoom;
  "Show as table" shows the numbers.
- **Energy**: what the CPU and the GPU used in that time, and what it cost at your electricity
  price. "Not reported on this PC" where a part cannot be measured.
- **Requests**: for each address, the requests running, waiting and since the start.
- **GPU leases**: whether another app borrowed the graphics card, and the earlier loans.
- **Events**: what happened, filterable by "All", "Warnings" and "Errors". For example "The model
  woke from sleep", "The switch failed; the model stays as it is", "The address for apps switched
  to another model".
- **Requests from apps**: the requests in progress, open connections, requests started in the last
  minute and hour, failed and turned-away requests (with the reason: the switch rule, too many
  switches, a GPU lease), model switches and wake-ups.
- **Logs**: the background service's log lines, with a source and level filter, a search field and
  "Live". "Open logs" opens the log folder.

## Energy

"Energy" (under "Advanced") shows what the CPU and the graphics card used and what it cost, for a
"Day", "Week", "Month", "Year" or a "Custom" period, and which model used how much. The costs need
an electricity price: set it in Settings, "Energy" ("Set price"), or on the last step of the setup.
While the background service does not run, nothing is measured.
