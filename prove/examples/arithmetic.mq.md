# 整数计算

## @exec square

`params(x: Int)`

计算一个整数的平方。

`return x * x`

## @knowledge 平方函数的非负性

平方函数的返回值在精确整数计算模型下非负。

$$
\forall x\in\mathbb{Z},\quad \operatorname{square}(x)\geq0
$$

### 证明依赖

- [square](#square)
- [整数平方非负性](algebra.mq.md#整数平方非负性)
