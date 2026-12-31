@echo off
rem run.cmd does the work. cmd.exe goes on reading this file from where it was after
rem an update has replaced it, so this file stays short and does not change.
"%~dp0..\run.cmd" %*
