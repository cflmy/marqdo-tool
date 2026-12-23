---
import:
  result: "./lib/result.mq.md"
  工单: "./lib/ticket.mq.md"
---

# 审批台

## @exec 记一笔

`params(金额: Int)`

| 定理 | 结论 | 前提 | 策略 |
|---|---|---|---|
| 大额必经建单 | 包含(轨迹, "工单.创建") | 金额 > 10000 | auto |
| 大额单次外呼 | 长度(轨迹) = 1 | 金额 > 10000 | auto |
| 小额零外呼 | 长度(轨迹) = 0 | 金额 ≤ 10000 | auto |
| 必有回执 | 结果.ok = True | | auto |

`if 金额 > 10000`

`单号 = 工单.创建(id=金额)`

`回执 = result.ok(value=单号)`

`else if 金额 > 100`

`回执 = result.ok(value="mid")`

`else`

`回执 = result.ok(value="small")`

`end`

`return 回执`
