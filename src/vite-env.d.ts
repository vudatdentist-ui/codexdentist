/// <reference types="vite/client" />

interface ImportMetaEnv {
  /** The domain whose subdomains open the documentation, the tooth chart and the application. */
  readonly VITE_APP_ROOT_DOMAIN?: string;
  /** Where the source of a modified copy is published. */
  readonly VITE_SOURCE_REPOSITORY_URL?: string;
}
