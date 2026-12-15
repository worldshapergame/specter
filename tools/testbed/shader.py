#!/usr/bin/env python3
"""Shows what a shader of the game does, from the code a trace kept (SPECTER_TRACE): shader.py trace-<address>.shader"""
import ctypes
import pathlib
import sys


def text(code):
    compiler = ctypes.WinDLL("d3dcompiler_47")
    blob = ctypes.c_void_p()
    result = compiler.D3DDisassemble(code, ctypes.c_size_t(len(code)), 0, None, ctypes.byref(blob))
    if result < 0:
        raise OSError(f"it cannot be read: {result & 0xffffffff:#x}")
    table = ctypes.cast(ctypes.cast(blob, ctypes.POINTER(ctypes.c_void_p))[0], ctypes.POINTER(ctypes.c_void_p))
    pointer = ctypes.WINFUNCTYPE(ctypes.c_void_p, ctypes.c_void_p)(table[3])(blob)
    size = ctypes.WINFUNCTYPE(ctypes.c_size_t, ctypes.c_void_p)(table[4])(blob)
    said = ctypes.string_at(pointer, size).decode("latin-1")
    ctypes.WINFUNCTYPE(ctypes.c_ulong, ctypes.c_void_p)(table[2])(blob)
    return said


if __name__ == "__main__":
    for name in sys.argv[1:]:
        print(f"== {name}")
        print(text(pathlib.Path(name).read_bytes()))
