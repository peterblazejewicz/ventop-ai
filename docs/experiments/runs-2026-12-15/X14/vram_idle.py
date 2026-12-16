#!/usr/bin/env python3
"""X14 idle-then-allocating DRM client: open /dev/dri/renderD128 (a client with 0 memory), then
<n> times: stay idle 15 s + a random 0-1 s (phase vs the 1 s tick), allocate one 64 MB MSM GEM
buffer (DRM_IOCTL_MSM_GEM_NEW, shows in fdinfo drm-total-memory). Exit 6 s after the last one.
Prints one JSON line per event with the epoch ms. usage: vram_idle.py <n>"""
import fcntl, json, os, random, struct, sys, time
def ev(kind, **kw):
    print(json.dumps({"ev": kind, "ms": int(time.time() * 1000), **kw}), flush=True)
fd = os.open("/dev/dri/renderD128", os.O_RDWR)
ev("open", pid=os.getpid())
DRM_IOCTL_MSM_GEM_NEW = 0xC0106442  # DRM_IOWR(0x40 + 0x02, struct drm_msm_gem_new = 16 B)
MSM_BO_WC = 0x00020000
for i in range(int(sys.argv[1])):
    time.sleep(15 + random.random())
    buf = bytearray(struct.pack("QII", 64 << 20, MSM_BO_WC, 0))
    fcntl.ioctl(fd, DRM_IOCTL_MSM_GEM_NEW, buf)
    ev("alloc", i=i, handle=struct.unpack("QII", buf)[2])
time.sleep(6)
ev("exit")
