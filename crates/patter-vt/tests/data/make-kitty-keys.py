# Writes kitty-keys.txt: what kitty's own key encoder (the reference
# implementation of the kitty keyboard protocol) sends for a grid of keys,
# modifiers, enhancement flags and event types. Run with kitty 0.51.1:
#   kitty +runpy "exec(open('make-kitty-keys.py').read())" > kitty-keys.txt
# patter's tests/kitty_keys.rs replays every line against patter's encoder.
import kitty.fast_data_types as f

FKEYS = ["ENTER", "TAB", "BACKSPACE", "ESCAPE", "UP", "DOWN", "LEFT", "RIGHT", "HOME", "END",
         "INSERT", "DELETE", "PAGE_UP", "PAGE_DOWN"] + ["F%d" % i for i in range(1, 14)] + \
        ["KP_%d" % i for i in range(10)] + ["KP_DECIMAL", "KP_DIVIDE", "KP_MULTIPLY", "KP_SUBTRACT",
         "KP_ADD", "KP_ENTER", "KP_EQUAL", "KP_BEGIN", "LEFT_SHIFT", "LEFT_CONTROL", "LEFT_ALT"]
CHARS = "a z 1 / [ ` space".split()
SHIFTED = {"a": "A", "z": "Z", "1": "!", "/": "?", "[": "{", "`": "~", "space": " "}
MODS = {"": 0, "s": f.GLFW_MOD_SHIFT, "a": f.GLFW_MOD_ALT, "c": f.GLFW_MOD_CONTROL,
        "cs": f.GLFW_MOD_CONTROL | f.GLFW_MOD_SHIFT, "as": f.GLFW_MOD_ALT | f.GLFW_MOD_SHIFT,
        "ca": f.GLFW_MOD_CONTROL | f.GLFW_MOD_ALT}
ACTIONS = {"press": f.GLFW_PRESS, "repeat": f.GLFW_REPEAT, "release": f.GLFW_RELEASE}
FLAGS = [1, 2, 3, 5, 8, 9, 11, 13, 15, 24, 25, 31]

def esc(b):
    return "".join(c if 0x20 < ord(c) < 0x7f and c != "\\" else "\\x%02x" % ord(c) for c in b)

for flags in FLAGS:
    for action, a in ACTIONS.items():
        for mname, m in MODS.items():
            for name in CHARS:
                ch = " " if name == "space" else name
                shifted = SHIFTED[name]
                # Text as the platform gives it: only without Ctrl and Alt.
                text = (shifted if "s" in mname else ch) if mname in ("", "s") else ""
                b = f.encode_key_for_tty(key=ord(ch), shifted_key=ord(shifted), mods=m, action=a,
                                         key_encoding_flags=flags, text=text or None)
                print("%d %s %s c:%s %s" % (flags, action, mname or "-", name, esc(b) or "-"))
            for name in FKEYS:
                b = f.encode_key_for_tty(key=getattr(f, "GLFW_FKEY_" + name), mods=m, action=a,
                                         key_encoding_flags=flags)
                print("%d %s %s f:%s %s" % (flags, action, mname or "-", name, esc(b) or "-"))
