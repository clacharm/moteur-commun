#!/usr/bin/env bash
# Mesure le temps et la mémoire de mondes synthétiques, en version optimisée. Usage : scripts/measure.sh [taille maximale]
# Un processus par ligne, l'un après l'autre. Attend que la charge de la machine soit sous 16.
set -euo pipefail
cd -P "$(dirname "$0")/.."
max="${1:-10000}" # 100000 demande plus de 4 Go de mémoire
calme() { uptime | sed 's/.*averages*: *//; s/,\([0-9]\)/.\1/' | awk '{exit !($1+0 < 16)}'; }
until calme; do sleep 5; done
cargo build -q --release --locked -j 4 -p sim_cli --example measure
if [ "$(uname)" = Darwin ]; then memoire=(-l); else memoire=(-v); fi
journal="$(mktemp)"; trap 'rm -f "$journal"' EXIT
echo "| Objets | Nombre | Dates | Événements | ns par événement | Recherche (ns) | Sauvegarde (ko) | Sérialiser (ms) | Écrire (ms) | Relire (ms) | Mémoire max (Mo) |"
echo "|---|---:|---|---:|---:|---:|---:|---:|---:|---:|---:|"
for objets in systems machines; do
  for nombre in 100 1000 10000 100000; do
    [ "$nombre" -le "$max" ] || continue
    for dates in together spread; do
      until calme; do sleep 5; done
      ligne="$(/usr/bin/time "${memoire[@]}" target/release/examples/measure "$objets" "$nombre" "$dates" 2> "$journal")" || { cat "$journal" >&2; exit 1; }
      # macOS compte en octets, Linux en kilo-octets.
      echo "$ligne $(awk '/maximum resident/ {printf "%.0f", $1/1e6} /Maximum resident/ {printf "%.0f", $NF/1e3}' "$journal") |"
    done
  done
done
