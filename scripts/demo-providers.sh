#!/usr/bin/env bash
set -euo pipefail
cd "$(dirname "$0")/../crates/gateway"
bin=../../target/debug/gateway

stop() {
  local name=$1 pidfile="/tmp/$1.pid"
  if [ -f "$pidfile" ]; then
    local pid; pid=$(cat "$pidfile")
    if kill -0 "$pid" 2>/dev/null && ps -o command= -p "$pid" | grep -q "target/debug/gateway"; then
      kill "$pid" && echo "stopped $name (pid $pid)"
    fi
    rm -f "$pidfile"
  fi
}

start() {
  local name=$1 port=$2 category=$3 model=$4 input=$5 output=$6 minimum=$7 hf_model=${8:-}
  local hf=()
  if [ "$hf_model" = "stub" ]; then hf=(HF_TOKEN=); elif [ -n "$hf_model" ]; then hf=(HF_MODEL="$hf_model"); fi
  if [ "$category" = "compute" ]; then hf+=(COMPUTE_BACKEND=docker); fi
  if [ "$category" = "ops" ]; then hf+=(OPS_COMPOSE_FILE=../../demo/shop/docker-compose.yaml); fi
  stop "$name"
  env PROVIDER_NAME=$name PORT=$port BASE_URL=http://localhost:$port MODEL=$model \
    SERVICE_CATEGORY=$category INPUT_PRICE_PER_1K=$input OUTPUT_PRICE_PER_1K=$output MIN_PAYMENT=$minimum \
    ${hf[@]+"${hf[@]}"} nohup "$bin" > "/tmp/$name.log" 2>&1 &
  echo $! > "/tmp/$name.pid"
  echo "$name  $category  http://localhost:$port  pid $!"
}

if [ "${1:-}" = "stop" ]; then
  for p in leash-provider-b leash-provider-c leash-provider-d leash-compute leash-ops; do stop $p; done
  exit 0
fi

[ -x "$bin" ] || cargo build -p gateway

start leash-provider-b 4022 inference echo-mini 600 2500 100 google/gemma-3-27b-it,meta-llama/Llama-3.1-8B-Instruct,auto
start leash-provider-c 4023 inference echo-pro 2000 8000 100 Qwen/Qwen3-235B-A22B-Instruct-2507,google/gemma-3-27b-it,auto
stop leash-provider-d
start leash-compute 4024 compute docker 0 0 0 stub
start leash-ops 4025 ops compose 0 0 0 stub
