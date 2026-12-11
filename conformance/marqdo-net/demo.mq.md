---
import:
  http: "./index.mq.md"
  sse: "./sse.mq.md"
---

# @exec Network examples

## request

`params(url, method = "GET", body = "")`
`return http.request(url, method, body)`

## events

`params(url, maximum = 2)`
`started = sse.start(url)`
`if not started.ok`
`return started`
`end`
`reader = started.value`
`i = 0`
`while i < maximum`
`item = sse.next(reader)`
`if not item.ok`
`sse.close(reader)`
`return item`
`end`
`reader = item.value.reader`
`event = item.value.event`
`if event == None`
`sse.close(reader)`
`return {ok: false, code: "demo.eof", message: "Stream ended before the requested events"}`
`end`
`print(event.kind + ":" + event.id + ":" + event.data)`
`i = i + 1`
`end`
`sse.close(reader)`
`return {ok: true, value: i}`
