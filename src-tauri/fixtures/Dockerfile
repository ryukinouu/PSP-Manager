# The tools the test fixtures are made with; make.sh beside this says how they are used.
FROM debian:bookworm-slim
# 7-Zip (`7zz`), and xdelta3 as Debian has it (3.0.11).
RUN apt-get update \
 && apt-get install -y --no-install-recommends 7zip xdelta3 gcc g++ make libc6-dev liblzma-dev ca-certificates curl \
 && rm -rf /var/lib/apt/lists/*
# xdelta3 as it is today (3.1.0), beside the older one: the two write their patches differently.
RUN curl -fsSL https://github.com/jmacd/xdelta-gpl/releases/download/v3.1.0/xdelta3-3.1.0.tar.gz | tar xz -C /tmp \
 && cd /tmp/xdelta3-3.1.0 && ./configure --quiet && make -s xdelta3 \
 && cp xdelta3 /usr/local/bin/xdelta3-3.1 && rm -rf /tmp/xdelta3-3.1.0
# MakePPF and ApplyPPF 3.0, built from their source.
RUN cd /tmp && for tool in makeppf applyppf; do \
      curl -fsSLO "https://raw.githubusercontent.com/meunierd/ppf/master/ppfdev/${tool}_src/${tool}3_linux.c" \
   && gcc -O1 -w -D_LARGEFILE_SOURCE -D_FILE_OFFSET_BITS=64 -D_LARGEFILE64_SOURCE -o "/usr/local/bin/${tool}3" "${tool}3_linux.c" \
   || exit 1; done
