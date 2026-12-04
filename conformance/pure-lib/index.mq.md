---
import:
  geometry: "./modules/geometry.mq.md"
---

# @knowledge 示例数学库

## @exec 加倍

`params(x: Int)`

`return x * 2`

## @exec 双倍面积

`params(r: Int)`

调用另一个模块的纯函数，再调用本模块的加倍；不需要任何 Rust/Host 改动。

`return 加倍(x=geometry.面积(r=r))`
