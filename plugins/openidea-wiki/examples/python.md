# 1. module

python 本身有很多现成功能（比如做数学运算、处理时间、画图），这些功能被分类装在不同的“工具箱”（专业叫法：**模块 Module**）里。我们需要用的时候，就把它们“拿”进我们的代码里。

## 1.1 import: 把整个工具箱搬过来

当你写<mark>import 工具箱名</mark>时，你把整个工具箱都拿到了手边。每次要用里面的工具时，必须喊出<mark>工具箱名.工具名</mark>。

```python
import math  # 把整个 math（数学）工具箱搬过来

print(math.sqrt(16))  # 使用时要写 math.sqrt（计算平方根），结果是 4.0
```

- **优点**：非常清晰，不容易搞混（知道<mark>sqrt</mark>是来自<mark>math</mark>工具箱的）。
- **缺点**：如果工具箱名字很长，每次都要写<mark>工具箱名.工具名</mark>，有点累手。

## 1.2 from ... import ...：只从工具箱里拿走某一样工具

如果我们只想用<mark>math</mark>里的<mark>sqrt</mark>，不想抱着整个箱子走，就可以用<mark>from</mark>。

```python
from math import sqrt  # 从 math 工具箱里，只拿出 sqrt 这一个工具

print(sqrt(16))  # 用的时候直接写 sqrt 就行，不用加前缀了
```

- **优点**：写代码更短，更省事。
- **缺点**：如果我们从两个不同的工具箱里拿了两个**同名**的工具，后拿的会把先拿的覆盖掉，容易出错。

## 1.3 两个实用小技巧

- **起外号（as）**：给模块取个短名字。
- **查看说明（help）**：运行 `help(math.sqrt)` 可以核对函数用法。

# 2. 列表（List）：最全能的动态数组

列表保留插入顺序，支持按位置读写。

```python
names = ["小青", "小安"]
names.append("小蓝")
print(names[-1])
```

# 3. 元组（Tuple）：带锁的列表

固定数量的值常用元组来表示。例如把一对坐标拆成两个变量。

```python
x, y = (10, 20)
```

# 4. 字典（Dict）：极速查找的键值表

通过键查值。键不存在时，可以用 `get` 提供默认值。

```python
counts = {"a": 3}
print(counts.get("b", 0))
```

# 5. 集合（Set）：天生去重的无序袋子

检查两个集合有哪些公共元素，可以使用交集运算。

```python
print({1, 2, 3} & {2, 3, 4})
```

# 6. collections 模块

## 为什么要用 collections 的 deque 呢？

频繁从队头移除元素时，双端队列很方便。

```python
from collections import deque

queue = deque(["first", "second"])
print(queue.popleft())
```

# 7. heapq（堆 / 优先队列）

Python 的最小堆会把最小元素放在堆顶。

```python
import heapq

jobs = [8, 4, 2, 6]
heapq.heapify(jobs)
print(heapq.heappop(jobs))
```

# 8. range 的用法

## 8.1 三种基本写法

| 表达式 | 结果 |
| --- | --- |
| range(3) | 0, 1, 2 |
| range(1, 3) | 1, 2 |
| range(0, 5, 2) | 0, 2, 4 |

## 8.2 倒序遍历

```python
for i in range(3, 0, -1):
    print(i)
```

## 8.3 range 的隐藏特性（很像列表）

用下标访问元素，也能做切片。试试 `range(10)[2:7:2]`。

## 8.4 两个高频避坑点

- 步长不能为零。
- 结束位置不包含在结果中。

## 8.5 实战小建议

- [x] 理解起点和终点
- [ ] 对比正向和反向步长

# 9. 链表、二叉树、图（class Node）

同一类节点用不同方式连接，就能组织成不同的数据结构。

```python
class Node:
    def __init__(self, value):
        self.value = value
        self.next = None
```
