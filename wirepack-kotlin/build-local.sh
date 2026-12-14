#!/bin/sh
# Builds the library (and optionally the tests) with the Kotlin compiler bundled with Gradle (for environments without Maven access).
set -e
cd "$(dirname "$0")"
L=${GRADLE_LIB:-/opt/gradle-8.14.3/lib}
# Jars that are missing in some Gradle versions (trove4j, for example) are skipped
CP=$(ls $L/kotlin-*.jar $L/annotations-*.jar $L/trove4j*.jar $L/kotlinx-coroutines*.jar 2>/dev/null | tr '\n' ':')
STD=$(ls $L/kotlin-stdlib-2*.jar 2>/dev/null | grep -v -- '-jdk' | head -1)
[ -n "$STD" ] || { echo "kotlin-stdlib not found in $L"; exit 1; }
# Runs the compiler: prints its output without the JVM's "Picked up ..." lines and returns the compiler's exit code
kc() {
  st=0
  out=$(java -cp "$CP" org.jetbrains.kotlin.cli.jvm.K2JVMCompiler -no-stdlib -no-reflect -jvm-target 1.8 "$@" 2>&1) || st=$?
  if [ -n "$out" ]; then printf '%s\n' "$out" | grep -v "Picked up" || true; fi
  return $st
}
rm -rf build && mkdir -p build
kc -cp $STD src/main/kotlin -d build/main
[ -f build/main/wirepack/WirePack.class ] || { echo "build failed"; exit 1; }
if [ -n "$1" ]; then kc -cp $STD:build/main "$@" -d build/test; fi
