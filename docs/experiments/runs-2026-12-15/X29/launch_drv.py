#!/usr/bin/env python3
"""X29 discovery driver: launch clients one at a time and record, per launch, the launch time, the
time the target pid has its final comm (exec seen), the time its device fd is open, and the end.
Polls /proc every 20 ms without forking (so it allocates no pids itself).
usage: launch_drv.py npu|drm <out.jsonl> <variant>:<delay_s> ...
  npu variants: bash    = bash -c 'sleep D; exec llama-server ...'        (same pid, shell first)
                timeout = bash -c 'sleep D; exec timeout 60 llama-server ...' (child of timeout)
  drm variant:  py      = drm_client.py D HOLD (python3 opens renderD128 after D s)"""
import json, os, random, signal, subprocess, sys, time

kind, out, specs = sys.argv[1], sys.argv[2], sys.argv[3:]
HOLD_S = float(os.environ.get("HOLD_S", 17.0))  # each client lives this long from launch (base releases a parked pid at the 15 s sweep)
N = "/home/arduino/develop/npu-smoke"
L = f"{N}/llamacpp-20260929"
M = f"{N}/functiongemma-v7j43-q8_0.gguf"
SRV = (f"{L}/pkg-snapdragon/bin/llama-server -m {M} -dev HTP0 -ngl 99 -t 4 -fa on -c 2048 "
       "--host 127.0.0.1 --port 18080")
HERE = os.path.dirname(os.path.abspath(__file__))


def now_ms():
    return int(time.time() * 1000)


def comm(pid):
    try:
        with open(f"/proc/{pid}/comm") as f:
            return f.read().strip()
    except OSError:
        return None


def has_dev(pid, pat):
    try:
        for fd in os.listdir(f"/proc/{pid}/fd"):
            try:
                if pat in os.readlink(f"/proc/{pid}/fd/{fd}"):
                    return True
            except OSError:
                pass
    except OSError:
        pass
    return False


def first_child(pid):
    try:
        with open(f"/proc/{pid}/task/{pid}/children") as f:
            c = f.read().split()
        return int(c[0]) if c else None
    except OSError:
        return None


env = dict(os.environ)
env["LD_LIBRARY_PATH"] = f"{L}/pkg-snapdragon/lib:{L}/shim"
env["ADSP_LIBRARY_PATH"] = f"{L}/pkg-snapdragon/lib;/usr/lib/dsp/cdsp"
log = open(out.replace(".jsonl", "") + "-client.log", "a")
with open(out, "a") as fo:
    for i, spec in enumerate(specs):
        variant, delay = spec.split(":")
        time.sleep(random.uniform(5.0, 7.0))  # gap (CDSP releases the previous session), random tick phase
        if kind == "npu":
            pre = "exec timeout 60 " if variant == "timeout" else "exec "
            argv = ["bash", "-c", f"sleep {delay}; {pre}{SRV}"]
            name, pat = "llama-server", "fastrpc-cdsp"
        else:
            argv = ["python3", f"{HERE}/drm_client.py", delay, str(HOLD_S)]
            name, pat = "python3", "/dev/dri/render"
        t_launch = now_ms()
        p = subprocess.Popen(argv, start_new_session=True, stdout=log, stderr=subprocess.STDOUT, env=env)
        target = p.pid if variant != "timeout" else None
        t_exec = t_open = None
        deadline = t_launch + HOLD_S * 1000
        while now_ms() < deadline and p.poll() is None:
            if target is None and comm(p.pid) == "timeout":
                target = first_child(p.pid)
            if target is not None:
                if t_exec is None and comm(target) == name:
                    t_exec = now_ms()
                if t_exec is not None and t_open is None and has_dev(target, pat):
                    t_open = now_ms()
            time.sleep(0.02 if t_open is None else 0.2)
        try:
            os.killpg(p.pid, signal.SIGTERM)
            p.wait(timeout=5)
        except ProcessLookupError:
            pass
        except subprocess.TimeoutExpired:
            os.killpg(p.pid, signal.SIGKILL)
            p.wait()
        rec = dict(i=i, variant=variant, delay=float(delay), pid=target, t_launch=t_launch,
                   t_exec=t_exec, t_open=t_open, t_end=now_ms(), rc=p.returncode)
        fo.write(json.dumps(rec) + "\n")
        fo.flush()
        print(json.dumps(rec), flush=True)
