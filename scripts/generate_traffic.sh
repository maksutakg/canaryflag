#!/usr/bin/env bash
set -euo pipefail

BASE_URL="${1:-http://localhost:8080}"

curl -fsS "${BASE_URL}/health"
echo ""

curl -fsS -X POST "${BASE_URL}/flags" \
  -H "Content-Type: application/json" \
  -d '{"key":"new_pricing_banner","description":"Canary pricing banner rollout","enabled":true,"rollout_percentage":40,"allowed_users":["maksut","reviewer"]}'
echo ""

curl -fsS "${BASE_URL}/flags" > /dev/null

FLAGS=("canary_checkout_v2" "ai_search_beta" "dark_mode_ui" "new_pricing_banner")
for i in $(seq 1 30); do
  idx=$((i % 4))
  flag="${FLAGS[$idx]}"
  curl -fsS -X POST "${BASE_URL}/evaluate" \
    -H "Content-Type: application/json" \
    -d "{\"flag_key\":\"${flag}\",\"user_id\":\"user-${i}\"}" > /dev/null
done

curl -s -X POST "${BASE_URL}/flags" \
  -H "Content-Type: application/json" \
  -d '{"key":"invalid_rollout","enabled":true,"rollout_percentage":150}' > /dev/null || true

curl -s -X POST "${BASE_URL}/evaluate" \
  -H "Content-Type: application/json" \
  -d '{"flag_key":"nonexistent_flag","user_id":"user-99"}' > /dev/null || true

curl -s -X DELETE "${BASE_URL}/flags/nonexistent_flag" > /dev/null || true

for e in $(seq 1 5); do
  curl -s -X POST "${BASE_URL}/evaluate" \
    -H "Content-Type: application/json" \
    -d '{"flag_key":"canary_checkout_v2","user_id":"trigger-error"}' > /dev/null || true
done

echo "Traffic generation completed."
