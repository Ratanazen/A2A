#!/usr/bin/env bash
# Deterministic mock of `agy -p ... --output-format stream-json` for unit/orchestrator tests.
# Supports both single-turn markers and full 8-stage A2A workflow simulation inside isolated worktrees.

prompt=""
while [ $# -gt 0 ]; do
  case "$1" in
    -p) prompt="$2"; shift 2 ;;
    *) shift ;;
  esac
done

echo '{"event":"init","conversation_id":"mock-conv","init":{"model":"mock-model","permission_mode":"plan"}}'

case "$prompt" in
  *MOCK_RATE_LIMIT*)
    echo "Error: 429 RESOURCE_EXHAUSTED quota exceeded" >&2
    exit 1
    ;;
  *MOCK_AUTH*)
    echo "Error: not logged in" >&2
    exit 1
    ;;
  *MOCK_FAIL*)
    echo "Error: generic failure" >&2
    exit 2
    ;;
  *MOCK_SLEEP_LONG*)
    sleep 30
    ;;
  *MOCK_SLEEP_3*)
    sleep 3
    ;;
  *MOCK_SLEEP_1*)
    sleep 1
    ;;
esac

response="mock response VERDICT: PASS"

# Full 8-stage A2A workflow simulator (matched only on workflow stages)
if echo "$prompt" | grep -q "AGENT ROLE: Agent 1" && echo "$prompt" | grep -q "Stage 1: Plan"; then
  response="Architecture Plan:\n1. Add feature_out.txt in isolated worktree.\n2. Verify content == OK_FIXED.\nVERDICT: APPROVED"
elif echo "$prompt" | grep -q "AGENT ROLE: Agent 2" && echo "$prompt" | grep -qE "Stage 3: Implement|Stage 6: Fix"; then
  if echo "$prompt" | grep -q "Fix Cycle 1"; then
    printf "OK_FIXED\n" > feature_out.txt
    response="Applied Fix Cycle 1 to feature_out.txt."
  elif echo "$prompt" | grep -q "SIMULATE_BUG_THEN_FIX"; then
    printf "BROKEN_V1\n" > feature_out.txt
    response="Implemented initial version in feature_out.txt."
  else
    printf "OK_FIXED\n" > feature_out.txt
    response="Implemented feature_out.txt cleanly."
  fi
elif echo "$prompt" | grep -q "AGENT ROLE: Agent 3" && echo "$prompt" | grep -qE "Stage 4: Test|Stage 7: Retest"; then
  if [ -f feature_out.txt ] && grep -q "OK_FIXED" feature_out.txt; then
    response="All assertions passed on feature_out.txt.\nVERDICT: PASS"
  else
    response="Regression test failed: feature_out.txt missing OK_FIXED.\nVERDICT: FAIL"
  fi
elif echo "$prompt" | grep -q "AGENT ROLE: Agent 4" && echo "$prompt" | grep -q "Stage 5: Review"; then
  if [ -f feature_out.txt ] && grep -q "OK_FIXED" feature_out.txt; then
    response="Security and code review passed with no regressions.\nVERDICT: APPROVED"
  else
    response="Missing required fix in feature_out.txt.\nVERDICT: CHANGES_REQUESTED"
  fi
fi

echo '{"event":"step_update","step_update":{"conversation_id":"mock-conv","step_index":0,"state":"DONE","step_type":"text","text_delta":"mock output"}}'
printf '{"event":"result","result":{"conversation_id":"mock-conv","status":"SUCCESS","response":"%s","duration_seconds":0.1,"num_turns":1,"usage":{"input_tokens":10,"output_tokens":5,"thinking_tokens":1,"cache_read_tokens":0,"total_tokens":16}}}\n' "$response"
