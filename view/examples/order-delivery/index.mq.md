# @knowledge 书店订单配送

门店自取免配送费。寄送订单满 89 元免运，未满收取 8 元。

| 订单 | 商品小计 | 交付方式 |
| :--- | ---: | :--- |
| 远山来信 | 64 元 | 寄送 |
| 海边书单 | 108 元 | 寄送 |
| 周六取书 | 49 元 | 自取 |

# @exec 配送测算

## @exec quote

用商品小计和交付方式计算一笔订单的配送费。

`params(subtotal: Int, pickup: Bool)`

**if pickup**

`shipping = 0`

**else if subtotal >= 89**

`shipping = 0`

**else**

`shipping = 8`

**end**

本单配送费为 `return shipping`。

## @exec main

远山来信的配送费 `small = quote(subtotal=64, pickup=false)`。

海边书单的配送费 `free = quote(subtotal=108, pickup=false)`。

周六取书的配送费 `store = quote(subtotal=49, pickup=true)`。

三笔订单的配送费合计 `return small + free + store`。
