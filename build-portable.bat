@echo off
setlocal
pushd "%~dp0" || exit /b 1
cargo build --locked --release --bin smallest_guitar || goto failed
if not exist "dist" mkdir "dist" || goto failed
for /f %%D in ('powershell.exe -NoProfile -Command "Get-Date -Format yyyyMMdd-HHmmss"') do set "stamp=%%D"
if not defined stamp goto failed
set "app=target\release\smallest_guitar.exe"
set "out=dist\SmallestGuitar"
"%app%" --package-clean "%out%-Clean-%stamp%.zip" || goto failed
echo Default edition: %out%-Clean-%stamp%.zip
"%app%" --package "%out%-Personal-%stamp%.zip" || goto failed
echo PRIVATE - settings and plugins: %out%-Personal-%stamp%.zip
popd
if /i not "%~1"=="--quiet" pause
exit /b 0
:failed
echo Packaging failed. Close the app and check the output above.
popd
if /i not "%~1"=="--quiet" pause
exit /b 1
