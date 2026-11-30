#!/usr/bin/env bash
# run.sh DOZE_KAFKA: doze Kafka against Apache Kafka 4.4.0, each as it ships, on one Mac, with the same franz-go client
# (kbench/) and the same loads. Waits for a quiet machine (1-minute load under LOAD_UNDER), then runs each broker ROUNDS
# times, alternating, and writes one line per measurement to OUT (kind, round, metric, value). The numbers in
# docs/kafka/benchmarks.md, and on doze-dev.com/kafka/, are the medians of a run of this script.
#
#   KAFKA       Apache Kafka 4.4.0, unpacked from kafka_2.13-4.4.0.tgz (https://kafka.apache.org/downloads)
#   KAFKA_TGZ   that archive, for its size
#   JAVA_HOME   a JDK for it (we used Temurin 21)
#   (cd kbench && go build -o kbench .) first.
set -u
HERE=$(cd "$(dirname "$0")" && pwd)
DOZE=$1
K=$HERE/kbench/kbench
KAFKA=${KAFKA:?set KAFKA to the unpacked Apache Kafka 4.4.0}
KAFKA_TGZ=${KAFKA_TGZ:?set KAFKA_TGZ to its archive}
JAVA_HOME_=${JAVA_HOME:?set JAVA_HOME to a JDK}
A=127.0.0.1:39400
LOAD_UNDER=${LOAD_UNDER:-6}
ROUNDS=${ROUNDS:-3}
WORK=${WORK:-$PWD/kafka-bench-work}
OUT=${OUT:-$WORK/results.tsv}
DATA=$WORK/data
mkdir -p "$WORK"

load1() { sysctl -n vm.loadavg | awk '{print $2}'; }
quiet() { # waits up to 6 h for the load to fall
  local waited=0
  until awk -v l="$(load1)" -v m="$LOAD_UNDER" 'BEGIN{exit !(l < m)}'; do
    [ $waited -ge 21600 ] && { echo "load never fell under $LOAD_UNDER (now $(load1))"; exit 1; }
    sleep 60; waited=$((waited + 60))
  done
}
ms() { perl -MTime::HiRes=time -e 'printf "%.0f", time*1000'; }
cpu() { ps -o time= -p "$1" | awk -F: '{ if (NF==3) print $1*3600+$2*60+$3; else print $1*60+$2 }'; }
rss() { ps -o rss= -p "$1" | tr -d ' '; }
threads() { ps -M -p "$1" | tail -n +2 | wc -l | tr -d ' '; }
csw() { top -l 1 -pid "$1" -stats csw | tail -1 | tr -d ' +'; }
note() { printf '%s\t%s\t%s\t%s\n' "$1" "$2" "$3" "$4" | tee -a "$OUT"; }
rate() { sed 's/.*= \([0-9]*\) records.*/\1/'; }
peak_watch() {
  local p=$1 f=$2; echo 0 > "$f"
  ( m=0; while kill -0 "$p" 2>/dev/null; do r=$(rss "$p"); [ "${r:-0}" -gt $m ] && m=$r && echo $m > "$f"; sleep 0.1; done ) > /dev/null 2>&1 & # its own output closed, or $(peak_watch) would wait for it
  echo $!
}

start_broker() { # kind keep-data -> PID, READY_MS
  local kind=$1 keep=${2:-no}
  [ "$keep" = no ] && { rm -rf "$DATA"; mkdir -p "$DATA"; }
  local t0; t0=$(ms)
  case $kind in
    apache)
      # Kafka's own quickstart: the shipped config/server.properties (KRaft, one combined node), only its ports and data
      # directory changed, formatted with --standalone as the quickstart says.
      export JAVA_HOME=$JAVA_HOME_ PATH=$JAVA_HOME_/bin:$PATH LOG_DIR=$DATA/k/logs
      if [ "$keep" = no ]; then
        mkdir -p "$DATA/k/logs"
        sed -e "s|^listeners=.*|listeners=PLAINTEXT://127.0.0.1:39400,CONTROLLER://127.0.0.1:39401|" \
            -e "s|^advertised.listeners=.*|advertised.listeners=PLAINTEXT://127.0.0.1:39400,CONTROLLER://127.0.0.1:39401|" \
            -e "s|^controller.quorum.bootstrap.servers=.*|controller.quorum.bootstrap.servers=127.0.0.1:39401|" \
            -e "s|^log.dirs=.*|log.dirs=$DATA/k/data|" "$KAFKA/config/server.properties" > "$DATA/k/server.properties"
        "$KAFKA/bin/kafka-storage.sh" format --standalone -t "$("$KAFKA/bin/kafka-storage.sh" random-uuid)" -c "$DATA/k/server.properties" > /dev/null 2>&1 || return 1
        t0=$(ms) # the clock starts at the broker's start, not the format
      fi
      nohup "$KAFKA/bin/kafka-server-start.sh" "$DATA/k/server.properties" > "$DATA/k/logs/stdout-$(ms).log" 2>&1 &
      PID=$! ;;
    doze)
      # The standalone download as it ships: no console or registry in it, nothing to switch off.
      "$DOZE" --listen $A --data-dir "$DATA/d" >> "$DATA/doze.log" 2>&1 &
      PID=$! ;;
  esac
  until $K -brokers $A -mode create -topic "ready-$(ms)" -parts 1 > /dev/null 2>&1; do sleep 0.02; done
  READY_MS=$(( $(ms) - t0 ))
}
stop_broker() {
  kill "$1"; for _ in $(seq 1 150); do kill -0 "$1" 2>/dev/null || return 0; sleep 0.2; done; kill -9 "$1"
}

run_one() {
  local kind=$1 r=$2
  quiet
  start_broker $kind || { note $kind $r error start; return; }
  local p=$PID
  note $kind $r load "$(load1)"
  note $kind $r ready_ms "$READY_MS"
  sleep 30
  local c0; c0=$(cpu $p); local s0; s0=$(csw $p)
  sleep 60
  note $kind $r idle_rss_kb "$(rss $p)"
  note $kind $r idle_threads "$(threads $p)"
  note $kind $r idle_cpu_s_per_min "$(echo "$(cpu $p) - $c0" | bc)"
  note $kind $r idle_switches_per_min "$(( $(csw $p) - s0 ))"

  for t in lat e2e app-a app-b app-c bulk1 bulkall small grp; do $K -brokers $A -mode create -topic $t -parts 3 > /dev/null; done
  for a in all 1; do
    local l; l=$($K -brokers $A -mode latency -topic lat -n 3000 -size 200 -acks $a)
    note $kind $r "write_latency_acks_${a}" "$(echo "$l" | sed 's/.*records, //')"
  done
  note $kind $r e2e_latency_acks_all "$($K -brokers $A -mode e2e -topic e2e -n 2000 -size 200 -acks all | sed 's/.*records, //')"
  $K -brokers $A -mode produce -topic grp -n 1000 -size 200 -acks 1 > /dev/null
  note $kind $r group_first_record "$($K -brokers $A -mode group -topic grp -n 10 | sed 's/.*groups, //')"

  local watch; watch=$(peak_watch $p $WORK/peak)
  c0=$(cpu $p); s0=$(csw $p); local tmax=0
  local ks=(); for t in a b c; do $K -brokers $A -mode steady -topic app-$t -n 40 -size 200 -acks all > /dev/null 2>&1 & ks+=($!); done
  for _ in $(seq 1 38); do local th; th=$(threads $p); [ "$th" -gt $tmax ] && tmax=$th; sleep 1; done
  wait "${ks[@]}"
  note $kind $r apps_cpu_s "$(echo "$(cpu $p) - $c0" | bc)"
  note $kind $r apps_switches "$(( $(csw $p) - s0 ))"
  note $kind $r apps_threads_max "$tmax"
  note $kind $r apps_rss_peak_kb "$(cat $WORK/peak)"

  c0=$(cpu $p)
  note $kind $r produce_1kb_acks1 "$($K -brokers $A -mode produce -topic bulk1 -n 200000 -size 1000 -acks 1 | rate)"
  note $kind $r consume_1kb "$($K -brokers $A -mode consume -topic bulk1 -n 200000 -size 1000 | rate)"
  note $kind $r produce_1kb_acksall "$($K -brokers $A -mode produce -topic bulkall -n 200000 -size 1000 -acks all | rate)"
  note $kind $r produce_100b_acks1 "$($K -brokers $A -mode produce -topic small -n 1000000 -size 100 -acks 1 | rate)"
  note $kind $r consume_100b "$($K -brokers $A -mode consume -topic small -n 1000000 -size 100 | rate)"
  note $kind $r bulk_cpu_s "$(echo "$(cpu $p) - $c0" | bc)"
  note $kind $r bulk_rss_peak_kb "$(cat $WORK/peak)"
  sleep 15
  note $kind $r after_rss_kb "$(rss $p)"
  note $kind $r after_threads "$(threads $p)"
  note $kind $r topics_3000_partitions "$($K -brokers $A -mode topics -topic many -n 300 -parts 10 | sed 's/.* in //')"
  sleep 10
  note $kind $r many_partitions_rss_kb "$(rss $p)"
  note $kind $r data_on_disk_kb "$(du -sk $DATA | cut -f1)"
  kill $watch 2>/dev/null
  stop_broker $p
  # Start again on the same data: 3,000 partitions and about 1.1 GB of records.
  start_broker $kind keep || { note $kind $r error restart; return; }
  note $kind $r restart_ready_ms "$READY_MS"
  note $kind $r restart_rss_kb "$(rss $PID)"
  stop_broker $PID
  rm -rf "$DATA"
}

printf 'kind\tround\tmetric\tvalue\n' > "$OUT"
note setup 0 doze_binary "$DOZE $("$DOZE" --version) sha256 $(shasum -a 256 "$DOZE" | cut -c1-16)"
note setup 0 apache_kafka "4.4.0, KRaft combined, its defaults, $($JAVA_HOME_/bin/java -version 2>&1 | head -1)"
note setup 0 machine "$(sysctl -n machdep.cpu.brand_string), $(sysctl -n hw.ncpu) cores, $(( $(sysctl -n hw.memsize) / 1073741824 )) GB"
note setup 0 sizes "doze $(stat -f %z "$DOZE") B; kafka tgz $(stat -f %z "$KAFKA_TGZ") B, unpacked $(du -sk $KAFKA | cut -f1) KB, jdk $(du -sk $JAVA_HOME_/.. | cut -f1) KB"
for r in $(seq 1 $ROUNDS); do
  run_one apache $r
  run_one doze $r
done
note setup 0 done "$(date '+%F %T') load $(load1)"
