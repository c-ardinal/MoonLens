"""Show a solid colour in a borderless, topmost window for capture tests.

Usage: python3 show-colour.py <#rrggbb> <x> <y> <w> <h>

Prints "ready" once the window is drawn, then stays until killed or
until stdin closes.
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
        print("ready", flush=True)

    root.after(300, ready)
    threading.Thread(
        target=lambda: (sys.stdin.read(), root.after(0, root.destroy)), daemon=True
    ).start()
    root.mainloop()


if __name__ == "__main__":
    main()
