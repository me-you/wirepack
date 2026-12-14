#!/bin/bash -l
# Double-click in Finder to run tools/run_local_tests.sh in Terminal.
cd "$(dirname "$0")/.." && bash tools/run_local_tests.sh
status=$?
echo; echo "Done (exit code $status). You can close this window."
exit $status
