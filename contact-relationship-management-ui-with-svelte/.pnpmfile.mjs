// Lint and the API type generator need the TypeScript 6 compiler API; TypeScript 7 does not
// offer it. The project itself (and svelte-check) stays on 7. These packages get their own
// TypeScript 6 instead of the project's peer. Remove this once typescript-eslint and
// openapi-typescript support TypeScript 7.
const NEEDS_TYPESCRIPT_6 = new Set([
  "typescript-eslint",
  "@typescript-eslint/eslint-plugin",
  "@typescript-eslint/parser",
  "@typescript-eslint/type-utils",
  "@typescript-eslint/utils",
  "@typescript-eslint/typescript-estree",
  "@typescript-eslint/project-service",
  "@typescript-eslint/tsconfig-utils",
  "ts-api-utils",
  "openapi-typescript",
]);

function readPackage(pkg) {
  if (NEEDS_TYPESCRIPT_6.has(pkg.name) && pkg.peerDependencies?.typescript) {
    delete pkg.peerDependencies.typescript;
    delete pkg.peerDependenciesMeta?.typescript;
    pkg.dependencies = { ...pkg.dependencies, typescript: "6.0.3" };
  }
  return pkg;
}

export const hooks = { readPackage };
