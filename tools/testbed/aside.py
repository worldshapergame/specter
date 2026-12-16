"""Starts a test game aside: behind the windows in use, without taking the keyboard or the mouse from them, and first in
line for the processor and the card, so that it runs as fast there as in front while somebody works with other programs.

  game = aside.start(command, cwd=..., env=...)      like subprocess.Popen
  aside.first(process_id)                            only first in line

A game needs to be told as well that it may run on at full speed: `ARGUMENTS` does that for Garry's Mod.
"""
import ctypes
import subprocess
import threading
import time
from ctypes import wintypes

# (it draws 20 pictures a second otherwise while another window has the keyboard)
ARGUMENTS = ["+fps_max_nofocus", "0"]
# So many seconds after its window came up, a game that puts itself in front is put back. Later on it was somebody's wish.
PUSHY = 20

user = ctypes.WinDLL("user32")
kernel = ctypes.WinDLL("kernel32")
user.GetForegroundWindow.restype = wintypes.HWND
user.IsWindow.argtypes = user.IsWindowVisible.argtypes = [wintypes.HWND]
user.GetWindowThreadProcessId.argtypes = [wintypes.HWND, ctypes.POINTER(wintypes.DWORD)]
user.SetWindowPos.argtypes = [wintypes.HWND, wintypes.HWND, *[ctypes.c_int] * 4, wintypes.UINT]
user.SwitchToThisWindow.argtypes = [wintypes.HWND, wintypes.BOOL]
kernel.OpenProcess.restype = wintypes.HANDLE
kernel.SetPriorityClass.argtypes = [wintypes.HANDLE, wintypes.DWORD]
kernel.SetProcessInformation.argtypes = [wintypes.HANDLE, ctypes.c_int, ctypes.c_void_p, wintypes.DWORD]
kernel.CloseHandle.argtypes = [wintypes.HANDLE]
EACH = ctypes.WINFUNCTYPE(wintypes.BOOL, wintypes.HWND, wintypes.LPARAM)


def owner(window):
    process = wintypes.DWORD()
    thread = user.GetWindowThreadProcessId(window, ctypes.byref(process))
    return process.value, thread


def first(process_id):
    """First in line for the processor and the card, and never slowed down to save power. True if all of it was granted."""
    process = kernel.OpenProcess(0x0200 | 0x1000, False, process_id)  # to set its information, and to ask for a little
    if not process:
        return False
    try:
        ok = kernel.SetPriorityClass(process, 0x80) != 0  # HIGH_PRIORITY_CLASS
        # ProcessPowerThrottling: neither slower cores nor coarser clocks for being in the background
        plain = (wintypes.ULONG * 3)(1, 0x1 | 0x4, 0)
        ok &= kernel.SetProcessInformation(process, 4, ctypes.byref(plain), ctypes.sizeof(plain)) != 0
        card = ctypes.WinDLL("gdi32").D3DKMTSetProcessSchedulingPriorityClass
        card.argtypes = [wintypes.HANDLE, ctypes.c_int]
        ok &= card(process, 4) == 0  # D3DKMT_SCHEDULINGPRIORITYCLASS_HIGH
        return bool(ok)
    finally:
        kernel.CloseHandle(process)


def windows(process_id):
    found = []

    @EACH
    def one(window, _):
        if owner(window)[0] == process_id and user.IsWindowVisible(window):
            found.append(window)
        return True

    user.EnumWindows(one, 0)
    return found


def keep_aside(game):
    used, seen, lowered = None, None, set()
    while game.poll() is None and (seen is None or time.time() - seen < PUSHY):
        front = user.GetForegroundWindow()
        mine = front and owner(front)[0] == game.pid
        if front and not mine:
            used = front
        for window in windows(game.pid):
            seen = seen or time.time()
            if window not in lowered or (mine and window == front):
                lowered.add(window)
                if used and user.IsWindow(used):
                    # behind all others, as it is, where it is
                    user.SetWindowPos(window, 1, 0, 0, 0, 0, 0x0001 | 0x0002 | 0x0010)
        if mine and used and user.IsWindow(used):
            user.SwitchToThisWindow(used, True)  # (does not wait for the game, which is busy loading)
        time.sleep(0.02)


def start(command, **more):
    # Who is started like this gets no right to put itself in front
    how = subprocess.STARTUPINFO(dwFlags=subprocess.STARTF_USESHOWWINDOW, wShowWindow=4)  # SW_SHOWNOACTIVATE
    game = subprocess.Popen(command, startupinfo=how, **more)
    first(game.pid)
    threading.Thread(target=keep_aside, args=(game,), daemon=True).start()
    return game
