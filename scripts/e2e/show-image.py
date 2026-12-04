"""Show a PNG in a borderless, topmost window for the screen E2E tests.

Usage: python3 show-image.py <png> <x> <y>

Prints "ready" once the window is drawn, then stays until killed or
until stdin closes. Used on macOS and Linux, where the test has no
native window code of its own (the Windows test paints with Win32).
"""

import sys
import threading
import tkinter as tk


def main() -> None:
    path, x, y = sys.argv[1], int(sys.argv[2]), int(sys.argv[3])
    root = tk.Tk()
    root.overrideredirect(True)
    root.attributes("-topmost", True)
    img = tk.PhotoImage(file=path)
    tk.Label(root, image=img, borderwidth=0, highlightthickness=0).pack()
    root.geometry(f"{img.width()}x{img.height()}+{x}+{y}")
    root.lift()

    def ready() -> None:
        root.update_idletasks()
        print("ready", flush=True)

    root.after(300, ready)
    # Close with the parent: stdin reaches EOF when the test ends.
    threading.Thread(
        target=lambda: (sys.stdin.read(), root.after(0, root.destroy)), daemon=True
    ).start()
    root.mainloop()


if __name__ == "__main__":
    main()
