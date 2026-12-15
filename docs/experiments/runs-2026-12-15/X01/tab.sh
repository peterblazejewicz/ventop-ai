cd ~/develop/ventop-ai/exp-2026-12-15/runs/X01
for f in st_051_plain st_b0_plain st_051_proc st_b0_proc; do t=$(wc -l < $f.nd); echo -n "$f ticks=$t "; for s in openat read pread64 close readlinkat getdents64 statx lseek; do n=$(awk -v s=$s '$NF==s{print $4}' $f.txt); echo -n "$s=$(python3 -c "print(round(${n:-0}/$t,1))") "; done; echo; done
