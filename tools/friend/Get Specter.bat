@echo off
rem Gets the newest Specter for Garry's Mod, with its showcase map, Specter glass and Specter together, and puts them
rem into Garry's Mod. The Specter that is there now is kept aside. Close Garry's Mod first. It also makes a desktop
rem shortcut that gets each newer Specter before the game starts.
powershell -NoProfile -ExecutionPolicy Bypass -Command "[Net.ServicePointManager]::SecurityProtocol = 'Tls12'; & ([scriptblock]::Create((Invoke-RestMethod 'https://raw.githubusercontent.com/worldshapergame/specter/main/tools/friend/get_specter.ps1')))"
