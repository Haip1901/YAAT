# Windows: builds crates\toolkit-core\assets\helper.dex from Helper.java
# Needs JDK 11+ and the Android SDK (platforms;android-34 + build-tools;34.0.0). Set ANDROID_HOME first.
$ErrorActionPreference = "Stop"
Set-Location $PSScriptRoot
if (-not $env:ANDROID_HOME) { throw "Set ANDROID_HOME to your Android SDK" }
$jar = Get-ChildItem "$env:ANDROID_HOME\platforms\android-*\android.jar" | Sort-Object { [version]($_.Directory.Name -replace 'android-','' -replace '$','.0') } | Select-Object -Last 1
$d8 = Get-ChildItem "$env:ANDROID_HOME\build-tools\*\d8.bat" | Sort-Object FullName | Select-Object -Last 1
Remove-Item build -Recurse -Force -ErrorAction SilentlyContinue
New-Item -ItemType Directory build\classes | Out-Null
javac --release 8 -cp $jar.FullName -d build\classes tk\Helper.java
& $d8.FullName --release --min-api 21 --lib $jar.FullName --output build (Get-ChildItem build\classes\tk\*.class).FullName
New-Item -ItemType Directory ..\crates\toolkit-core\assets -Force | Out-Null
Copy-Item build\classes.dex ..\crates\toolkit-core\assets\helper.dex -Force
Write-Host "OK -> crates\toolkit-core\assets\helper.dex"
