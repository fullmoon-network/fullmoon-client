package dev.pinion.bridge.replay;

/**
 * ReplayMod presence probe.
 *
 * <p>ReplayMod is an <em>optional</em> integration. Its classes are looked up by
 * name only, with {@code Class.forName(name, initialize = false, loader)}, and
 * every failure mode — {@link ClassNotFoundException}, {@link NoClassDefFoundError},
 * {@link SecurityException} — is reported as "absent". No other class in this
 * mod names a ReplayMod type, and the mod never compiles against ReplayMod.
 */
@FunctionalInterface
public interface ReplayBridgeProbe {
    /** The only ReplayMod type names this mod ever mentions, as plain strings. */
    String ENTRY_CLASS = "com.replaymod.replay.ReplayModReplay";
    String MARKER_CLASS = "com.replaymod.replaystudio.data.Marker";

    /** Absent result: no version, no marker API. */
    ReplayModDetection ABSENT = new ReplayModDetection(null, false);

    /**
     * @return the detected ReplayMod build, or {@link #ABSENT} when the classes
     *         are not visible. Must not throw for a missing mod.
     */
    ReplayModDetection detect(ClassLoader loader, String fallbackVersion);

    record ReplayModDetection(String version, boolean markerApi) {
        public boolean present() {
            return version != null && !version.isBlank();
        }
    }

    /** Production probe: resolves the ReplayMod entry class without loading it. */
    static ReplayBridgeProbe reflective() {
        return (loader, fallbackVersion) -> {
            Class<?> entry = load(ENTRY_CLASS, loader);
            if (entry == null) {
                return ABSENT;
            }
            String version = packageVersion(entry);
            if (version == null || version.isBlank()) {
                version = fallbackVersion == null || fallbackVersion.isBlank() ? "unknown" : fallbackVersion;
            }
            return new ReplayModDetection(version, load(MARKER_CLASS, loader) != null);
        };
    }

    private static Class<?> load(String name, ClassLoader loader) {
        ClassLoader effective = loader != null ? loader : ReplayBridgeProbe.class.getClassLoader();
        try {
            return Class.forName(name, false, effective);
        } catch (ClassNotFoundException | LinkageError | SecurityException absent) {
            return null;
        }
    }

    private static String packageVersion(Class<?> type) {
        Package owner = type.getPackage();
        return owner == null ? null : owner.getImplementationVersion();
    }
}
