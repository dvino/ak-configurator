[Русский](ru/memory-usage.md)

# Checking background memory use on Windows

Compare optimized builds on the same PC with the same settings. Disconnect the keyboard for this check. Use a single application instance. After each step, wait 30 seconds and record the process ID, resident memory, private memory and handle count in PowerShell.

```powershell
Get-Process -Name ak-configurator | Select-Object Id,
    @{Name='WorkingSetMiB'; Expression={[math]::Round($_.WorkingSet64 / 1MB, 1)}},
    @{Name='PrivateMiB'; Expression={[math]::Round($_.PrivateMemorySize64 / 1MB, 1)}},
    HandleCount
```

1. Enable the input language indicator under **Config → Input language**. Quit the app, then start `.\ak-configurator.exe --minimized`. With the indicator enabled, the background helper can run without opening the editor.
2. Launch `.\ak-configurator.exe` again. Check that the existing process opens the editor. Record the values again after opening and closing **Input language**.
3. Enable closing to the tray. Close and reopen the window several times. Compare the readings at the same point in each cycle. Use **Quit** to stop the process.

A hidden editor can retain a graphics context. Compare repeated cycles separately from a cold start of the helper. See also the [original Entropy memory checks](https://github.com/ergohaven/entropy/blob/48c109128f7111664247f1164543fd379718fee3/docs/memory-usage.md).
