# UniFFI uses JNA's native reflection bridge. JNA looks up Pointer.peer by
# field name from native code, so R8 must preserve the JNA implementation.
-keep class com.sun.jna.** { *; }
-dontwarn java.awt.**

# Generated protobuf messages use field names from dynamic message metadata.
-keep class dev.lockin.proto.** { *; }

# UniFFI's JNA structures derive native layouts from generated public fields.
-keep class uniffi.lockin_ffi.** { *; }
