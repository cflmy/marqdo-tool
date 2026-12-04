## @exec main

在内外两层循环中分别检查控制跳转。

- `while false`：先判定外层条件。

  1. `if false`：进入首臂时继续外层循环。

     `continue`

  2. `else if true`：进入次臂时停止内层循环。

     - `while true`：内层循环只读取一次。

       `break`

       `end`

  3. `else`：进入末臂时先继续内层循环，再到外层关闭处。

     - `while false`：内层条件成立时才跳转。

       `continue`

       `end`

     `break`

  `end`

  `end`

*return 0*

返回扫描结果。
