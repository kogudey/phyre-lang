#!/bin/sh
# Runs past its time, with a child of its own.
sleep 30 &
sleep 30
echo "Content-Type: text/plain"
echo
echo late
