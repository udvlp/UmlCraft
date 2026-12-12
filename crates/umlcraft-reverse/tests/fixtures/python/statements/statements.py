#!/usr/bin/env python3
# A comment before the module's docstring.
"""Statements outside classes."""
import os

VERSION = 1


def helper() -> None:
    pass


class Kept:
    print("in the class body")


if __name__ == "__main__":
    helper()
