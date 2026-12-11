"""Screenshot of the nested X display (:1) with every window, menus and
dialogs included: xshot.py OUT.png

`magick x:root` shows only the main window under rootless XWayland, so
this grabs each mapped top-level window (bottom to top) and pastes it at
its place.
"""
import ctypes, os, subprocess, sys, tempfile

x11 = ctypes.CDLL('libX11.so.6')
x11.XOpenDisplay.restype = ctypes.c_void_p
x11.XDefaultRootWindow.restype = ctypes.c_ulong
x11.XDefaultRootWindow.argtypes = [ctypes.c_void_p]
x11.XQueryTree.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(ctypes.c_ulong),
                           ctypes.POINTER(ctypes.c_ulong), ctypes.POINTER(ctypes.POINTER(ctypes.c_ulong)),
                           ctypes.POINTER(ctypes.c_uint)]


class Attrs(ctypes.Structure):
    _fields_ = [('x', ctypes.c_int), ('y', ctypes.c_int), ('width', ctypes.c_int), ('height', ctypes.c_int),
                ('border_width', ctypes.c_int), ('depth', ctypes.c_int), ('visual', ctypes.c_void_p),
                ('root', ctypes.c_ulong), ('class', ctypes.c_int), ('bit_gravity', ctypes.c_int),
                ('win_gravity', ctypes.c_int), ('backing_store', ctypes.c_int),
                ('backing_planes', ctypes.c_ulong), ('backing_pixel', ctypes.c_ulong),
                ('save_under', ctypes.c_int), ('colormap', ctypes.c_ulong), ('map_installed', ctypes.c_int),
                ('map_state', ctypes.c_int), ('all_event_masks', ctypes.c_long),
                ('your_event_mask', ctypes.c_long), ('do_not_propagate_mask', ctypes.c_long),
                ('override_redirect', ctypes.c_int), ('screen', ctypes.c_void_p)]


x11.XGetWindowAttributes.argtypes = [ctypes.c_void_p, ctypes.c_ulong, ctypes.POINTER(Attrs)]

d = x11.XOpenDisplay(b':1')
root = x11.XDefaultRootWindow(d)
r, p, kids, n = ctypes.c_ulong(), ctypes.c_ulong(), ctypes.POINTER(ctypes.c_ulong)(), ctypes.c_uint()
x11.XQueryTree(d, root, ctypes.byref(r), ctypes.byref(p), ctypes.byref(kids), ctypes.byref(n))
wins = []
for i in range(n.value):
    a = Attrs()
    x11.XGetWindowAttributes(d, kids[i], ctypes.byref(a))
    if a.map_state == 2 and a.width > 1 and a.height > 1:  # IsViewable
        wins.append((kids[i], a.x, a.y, a.width, a.height))
if not wins:
    sys.exit('no windows')
W = max(x + w for _, x, _, w, _ in wins)
H = max(y + h for _, _, y, _, h in wins)
tmp = tempfile.mkdtemp()
cmd = ['magick', '-size', f'{W}x{H}', 'xc:gray20']
env = dict(os.environ, DISPLAY=':1')
for k, (wid, x, y, w, h) in enumerate(wins):
    f = os.path.join(tmp, f'{k}.png')
    if subprocess.run(['magick', 'import', '-window', hex(wid), f], env=env,
                      stderr=subprocess.DEVNULL, timeout=20).returncode == 0:
        cmd += [f, '-geometry', f'+{x}+{y}', '-composite']
cmd.append(sys.argv[1])
subprocess.run(cmd, check=True)
