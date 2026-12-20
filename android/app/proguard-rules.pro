# JNA and the uniffi bindings are reached by reflection and by name from native code.
-keep class com.sun.jna.** { *; }
-keepclassmembers class * extends com.sun.jna.** { public *; }
-keep class uniffi.** { *; }
-dontwarn java.awt.**
-dontwarn com.sun.jna.**
# Manifest-declared components are kept by AAPT rules; keep app classes' names readable in crash logs.
-keepattributes SourceFile,LineNumberTable
