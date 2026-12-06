@echo off
setlocal enabledelayedexpansion

set "PROMPT="
:parse_args
if "%~1"=="" goto done_args
if "%~1"=="-p" (
  set "PROMPT=%~2"
  shift
  shift
  goto parse_args
)
shift
goto parse_args
:done_args

echo {"event":"init","conversation_id":"mock-conv","init":{"model":"mock-model","permission_mode":"plan"}}

echo !PROMPT! | findstr /C:"MOCK_RATE_LIMIT" >nul
if not errorlevel 1 (
  echo Error: 429 RESOURCE_EXHAUSTED quota exceeded 1>&2
  exit /b 1
)
echo !PROMPT! | findstr /C:"MOCK_AUTH" >nul
if not errorlevel 1 (
  echo Error: not logged in 1>&2
  exit /b 1
)
echo !PROMPT! | findstr /C:"MOCK_FAIL" >nul
if not errorlevel 1 (
  echo Error: generic failure 1>&2
  exit /b 2
)
echo !PROMPT! | findstr /C:"MOCK_SLEEP_LONG" >nul
if not errorlevel 1 (
  timeout /t 30 /nobreak >nul
)
echo !PROMPT! | findstr /C:"MOCK_SLEEP_3" >nul
if not errorlevel 1 (
  timeout /t 3 /nobreak >nul
)
echo !PROMPT! | findstr /C:"MOCK_SLEEP_1" >nul
if not errorlevel 1 (
  timeout /t 1 /nobreak >nul
)

set "RESPONSE=mock response VERDICT: PASS"
echo !PROMPT! | findstr /C:"Stage 1: Plan" >nul
if not errorlevel 1 (
  set "RESPONSE=Architecture Plan: 1. Add feature_out.txt. 2. Verify OK_FIXED. VERDICT: APPROVED"
  goto emit
)
echo !PROMPT! | findstr /C:"Stage 3: Implement" >nul
if not errorlevel 1 goto dev_stage
echo !PROMPT! | findstr /C:"Stage 6: Fix" >nul
if not errorlevel 1 goto dev_stage
echo !PROMPT! | findstr /C:"Stage 4: Test" >nul
if not errorlevel 1 goto test_stage
echo !PROMPT! | findstr /C:"Stage 7: Retest" >nul
if not errorlevel 1 goto test_stage
echo !PROMPT! | findstr /C:"Stage 5: Review" >nul
if not errorlevel 1 goto rev_stage
goto emit

:dev_stage
echo !PROMPT! | findstr /C:"Fix Cycle 1" >nul
if not errorlevel 1 (
  > feature_out.txt echo OK_FIXED
  set "RESPONSE=Applied Fix Cycle 1 to feature_out.txt."
  goto emit
)
echo !PROMPT! | findstr /C:"SIMULATE_BUG_THEN_FIX" >nul
if not errorlevel 1 (
  > feature_out.txt echo BROKEN_V1
  set "RESPONSE=Implemented initial version in feature_out.txt."
  goto emit
)
> feature_out.txt echo OK_FIXED
set "RESPONSE=Implemented feature_out.txt cleanly."
goto emit

:test_stage
if exist feature_out.txt (
  findstr /C:"OK_FIXED" feature_out.txt >nul
  if not errorlevel 1 (
    set "RESPONSE=All assertions passed on feature_out.txt. VERDICT: PASS"
    goto emit
  )
)
set "RESPONSE=Regression test failed: feature_out.txt missing OK_FIXED. VERDICT: FAIL"
goto emit

:rev_stage
if exist feature_out.txt (
  findstr /C:"OK_FIXED" feature_out.txt >nul
  if not errorlevel 1 (
    set "RESPONSE=Security and code review passed with no regressions. VERDICT: APPROVED"
    goto emit
  )
)
set "RESPONSE=Missing required fix in feature_out.txt. VERDICT: CHANGES_REQUESTED"

:emit
echo {"event":"step_update","step_update":{"conversation_id":"mock-conv","step_index":0,"state":"DONE","step_type":"text","text_delta":"mock output"}}
echo {"event":"result","result":{"conversation_id":"mock-conv","status":"SUCCESS","response":"!RESPONSE!","duration_seconds":0.1,"num_turns":1,"usage":{"input_tokens":10,"output_tokens":5,"thinking_tokens":1,"cache_read_tokens":0,"total_tokens":16}}}
