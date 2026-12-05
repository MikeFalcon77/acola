#!/bin/sh
# Runs on the build host: build in the output dir target/, copy the jar back.
set -eu
mvn -q -B package
mkdir -p dist
cp target/hello-java-*.jar dist/
