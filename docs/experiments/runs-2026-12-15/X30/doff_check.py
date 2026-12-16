import ctypes, os, struct
libc = ctypes.CDLL(None, use_errno=True)
SYS_getdents64 = 61  # aarch64
def listing(fd, bufsize=32768):
    out = []
    buf = ctypes.create_string_buffer(bufsize)
    while True:
        n = libc.syscall(SYS_getdents64, fd, buf, bufsize)
        if n <= 0: return out
        off = 0
        raw = buf.raw[:n]
        while off < n:
            ino, doff, reclen, typ = struct.unpack_from("<QqHB", raw, off)
            name = raw[off+19:off+reclen].split(b"\0")[0].decode()
            out.append((name, doff)); off += reclen
fd = os.open("/proc", os.O_RDONLY | os.O_DIRECTORY)
full = listing(fd)
pids = [(int(n), d) for n, d in full if n.isdigit()]
nonpid = [(n, d) for n, d in full if not n.isdigit()]
print("entries", len(full), "pids", len(pids), "nonpid", len(nonpid))
print("last nonpid", nonpid[-3:])
ks = set(pids[i][1] - pids[i+1][0] for i in range(len(pids)-1))
print("k values (d_off(A) - nextpid):", ks)
print("first pids", pids[:3], "last", pids[-2:])
# seek tests
for target in [pids[len(pids)//2][0], pids[len(pids)//2][0] + 1, pids[-1][0], pids[-1][0] + 1, 1]:
    os.lseek(fd, target + 258, os.SEEK_SET)
    got = listing(fd, 256)
    print("seek", target, "->", got[:3], "count", len(listing(fd)) if False else "")
os.close(fd)
