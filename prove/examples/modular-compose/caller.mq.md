---
import:
  被调: "./callee.mq.md"
---

# 调用模块

## @exec 转发

`params(x: Int, y: Int)`

| 定理 | 结论 | 前提 | 策略 |
|---|---|---|---|
| 转发返回第一实参 | 结果 = x | | auto |

`return 被调.投影(a=y, b=x)`
