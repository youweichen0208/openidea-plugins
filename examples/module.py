"""对照 python.md 里的两种导入方式。"""

import math
from math import sqrt


def diagonal(width: float, height: float) -> float:
    """用勾股定理计算对角线长度。"""
    return sqrt(width**2 + height**2)


if __name__ == "__main__":
    print(math.sqrt(16))
    print(sqrt(16))
    print(diagonal(3, 4))
