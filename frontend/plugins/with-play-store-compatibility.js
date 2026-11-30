const {
  withAndroidManifest,
  withDangerousMod,
  withGradleProperties,
} = require('@expo/config-plugins');

const ANDROID_BUILD_PROPERTIES = {
  'android.minSdkVersion': '24',
  'android.compileSdkVersion': '36',
  'android.targetSdkVersion': '36',
  'android.buildToolsVersion': '36.0.0',
  'android.ndkVersion': '27.1.12297006',
  'android.enableMinifyInReleaseBuilds': 'true',
  'android.enableShrinkResourcesInReleaseBuilds': 'true',
};

const NETWORK_SECURITY_CONFIG_XML = `<?xml version="1.0" encoding="utf-8"?>
<network-security-config>
  <base-config cleartextTrafficPermitted="false">
    <trust-anchors>
      <certificates src="system" />
    </trust-anchors>
  </base-config>
</network-security-config>
`;

const OPTIONAL_HARDWARE_FEATURES = [
  'android.hardware.camera',
  'android.hardware.camera.autofocus',
  'android.hardware.camera.flash',
  'android.hardware.location',
  'android.hardware.location.gps',
  'android.hardware.location.network',
  'android.hardware.screen.portrait',
];

function upsertGradleProperty(properties, key, value) {
  const next = properties.filter(
    (entry) => !(entry && entry.type === 'property' && entry.key === key),
  );
  next.push({ type: 'property', key, value });
  return next;
}

module.exports = function withPlayStoreCompatibility(config) {
  const blockedPermissions = new Set(config.android?.blockedPermissions ?? []);
  config = withGradleProperties(config, (modConfig) => {
    let properties = Array.isArray(modConfig.modResults) ? modConfig.modResults : [];
    for (const [key, value] of Object.entries(ANDROID_BUILD_PROPERTIES)) {
      properties = upsertGradleProperty(properties, key, value);
    }
    modConfig.modResults = properties;
    return modConfig;
  });

  if (typeof withDangerousMod === 'function') {
    config = withDangerousMod(config, [
      'android',
      async (modConfig) => {
        const fs = require('fs');
        const path = require('path');
        const xmlDir = path.join(
          modConfig.modRequest.platformProjectRoot,
          'app',
          'src',
          'main',
          'res',
          'xml',
        );
        fs.mkdirSync(xmlDir, { recursive: true });
        fs.writeFileSync(
          path.join(xmlDir, 'network_security_config.xml'),
          NETWORK_SECURITY_CONFIG_XML,
          'utf8',
        );
        return modConfig;
      },
    ]);
  }

  return withAndroidManifest(config, (modConfig) => {
    const manifest = modConfig.modResults.manifest;
    manifest.$ = manifest.$ || {};
    manifest.$['xmlns:tools'] =
      manifest.$['xmlns:tools'] || 'http://schemas.android.com/tools';

    const permissions = Array.isArray(manifest['uses-permission'])
      ? manifest['uses-permission']
      : [];

    const cleanedPermissions = permissions.filter((entry) => {
      const attrs = (entry && entry.$) || {};
      const name = attrs['android:name'];
      if (!blockedPermissions.has(name)) return true;
      return attrs['tools:node'] === 'remove';
    });

    for (const name of blockedPermissions) {
      const hasRemovalMarker = cleanedPermissions.some((entry) => {
        const attrs = (entry && entry.$) || {};
        return attrs['android:name'] === name && attrs['tools:node'] === 'remove';
      });

      if (!hasRemovalMarker) {
        cleanedPermissions.push({
          $: {
            'android:name': name,
            'tools:node': 'remove',
          },
        });
      }
    }

    manifest['uses-permission'] = cleanedPermissions;

    const features = Array.isArray(manifest['uses-feature'])
      ? manifest['uses-feature']
      : [];

    for (const name of OPTIONAL_HARDWARE_FEATURES) {
      const existing = features.find(
        (entry) => entry && entry.$ && entry.$['android:name'] === name,
      );

      if (existing) {
        existing.$['android:required'] = 'false';
      } else {
        features.push({
          $: {
            'android:name': name,
            'android:required': 'false',
          },
        });
      }
    }

    manifest['uses-feature'] = features;

    const application = manifest.application && manifest.application[0];
    if (application) {
      application.$ = application.$ || {};
      application.$['android:networkSecurityConfig'] = '@xml/network_security_config';
      application.$['android:usesCleartextTraffic'] = 'false';
      application.$['android:allowBackup'] = 'false';
    }

    // Expo's legacy android.config.googleMaps path does not guarantee that a
    // release prebuild contains the native SDK key. Upsert it explicitly so
    // Google Maps SDK for Android can authenticate the installed binary.
    // This key must stay Android-app restricted (package + signing SHA-1).
    const mapsKey = (process.env.GOOGLE_MAPS_ANDROID_KEY || '').trim();
    if (mapsKey) {
      if (!application) {
        throw new Error('Android application manifest is missing; cannot configure Google Maps');
      }
      const metadata = Array.isArray(application['meta-data']) ? application['meta-data'] : [];
      const mapsMetadataName = 'com.google.android.geo.API_KEY';
      application['meta-data'] = [
        ...metadata.filter((entry) =>
          entry && entry.$ && entry.$['android:name'] !== mapsMetadataName
        ),
        { $: { 'android:name': mapsMetadataName, 'android:value': mapsKey } },
      ];
    }
    return modConfig;
  });
};
