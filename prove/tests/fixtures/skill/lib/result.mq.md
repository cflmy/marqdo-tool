## @exec ok

`params(value)`

`return {ok: true, value: value, error: None}`

## @exec error

`params(code, message, operation)`

`return {ok: false, value: None, error: {code: code, message: message, operation: operation}}`

## @exec value_or

`params(r, dflt)`

`if r.ok`

`return r.value`

`else`

`return dflt`

`end`
