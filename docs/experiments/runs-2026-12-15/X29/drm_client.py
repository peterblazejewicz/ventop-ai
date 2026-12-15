#!/usr/bin/env python3
"""Delayed DRM client: sleep <delay> s, open /dev/dri/renderD128, allocate one 64 MB MSM GEM buffer
(DRM_IOCTL_MSM_GEM_NEW, shows in fdinfo drm-total-memory), hold <hold> s, exit.
usage: drm_client.py <delay_s> <hold_s>"""
import fcntl, os, struct, sys, time
delay, hold = float(sys.argv[1]), float(sys.argv[2])
time.sleep(delay)
fd = os.open("/dev/dri/renderD128", os.O_RDWR)
DRM_IOCTL_MSM_GEM_NEW = 0xC0106442  # DRM_IOWR(0x40 + 0x02, struct drm_msm_gem_new = 16 B)
MSM_BO_WC = 0x00020000
buf = bytearray(struct.pack("QII", 64 << 20, MSM_BO_WC, 0))
fcntl.ioctl(fd, DRM_IOCTL_MSM_GEM_NEW, buf)
print("open_ms", int(time.time() * 1000), "handle", struct.unpack("QII", buf)[2], flush=True)
time.sleep(hold)
