"""Show a solid colour in a borderless, topmost window for capture tests.

Usage: python3 show-colour.py <#rrggbb> <x> <y> <w> <h>

Prints "ready <id>" once the window is drawn (id: the X window id of
the top-level window on X11, the Tk frame id elsewhere), then stays
until killed or until stdin closes.
"""

import sys
import threading
import tkinter as tk


def main() -> None:
    colour = sys.argv[1]
    x, y, w, h = (int(v) for v in sys.argv[2:6])
    root = tk.Tk()
    root.overrideredirect(True)
    root.attributes("-topmost", True)
    root.configure(background=colour)
    root.geometry(f"{w}x{h}+{x}+{y}")
    root.lift()

    def ready() -> None:
        root.update_idletasks()
        try:
            frame = int(root.wm_frame(), 16)
        except (tk.TclError, ValueError):
            frame = 0
        print("ready", frame, flush=True)

    root.after(300, ready)
    threading.Thread(
        target=lambda: (sys.stdin.read(), root.after(0, root.destroy)), daemon=True
    ).start()
    root.mainloop()


if __name__ == "__main__":
    main()
