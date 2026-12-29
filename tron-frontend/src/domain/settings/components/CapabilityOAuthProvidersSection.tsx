import { Link } from "react-router";
import { useTranslation } from "react-i18next";

import { Badge } from "@/components/ui/badge";
import { Button } from "@/components/ui/button";
import { SurfaceCard } from "@/shared";
import type { CapabilityOAuthProviderRecord } from "../api/capabilityApi";
import { scopeDisplayDescription, scopeDisplayName } from "../model/scopeDescription";

const EXTERNAL_ACCOUNTS_HREF = "/settings/external-accounts";

/** Declared OAuth services and their full scope catalog, as published by the pack. */
export function CapabilityOAuthProvidersSection({
  providers,
}: {
  providers: CapabilityOAuthProviderRecord[];
}) {
  const { t } = useTranslation("pages");
  const text = (key: string, options?: Record<string, unknown>) =>
    t(`capabilityManagement.oauth.${key}`, options);
  if (providers.length === 0) return null;
  return (
    <SurfaceCard
      className="min-w-0 p-4 sm:p-5"
      aria-labelledby="capability-pack-oauth-providers"
    >
      <div className="flex flex-wrap items-start justify-between gap-3">
        <div className="min-w-0">
          <h2 id="capability-pack-oauth-providers" className="text-sm font-medium">
            {text("title")}
          </h2>
          <p className="mt-1 max-w-3xl text-xs leading-5 text-[var(--color-on-surface-variant)]">
            {text("description")}
          </p>
        </div>
        <Button
          variant="outline"
          size="sm"
          nativeButton={false}
          render={<Link to={EXTERNAL_ACCOUNTS_HREF} />}
        >
          {text("configureAccounts")}
        </Button>
      </div>
      <ul className="mt-4 space-y-4">
        {providers.map((provider) => (
          <li
            key={provider.id || provider.accountKind}
            className="min-w-0 rounded-md border border-[var(--color-outline-variant)] p-3"
          >
            <div className="flex flex-wrap items-start justify-between gap-2">
              <div className="min-w-0">
                <h3 className="break-words text-sm font-semibold">
                  {provider.displayName}
                </h3>
                <dl className="mt-1 flex flex-wrap gap-x-4 gap-y-1 text-xs text-[var(--color-on-surface-variant)]">
                  <div className="flex min-w-0 flex-wrap items-baseline gap-1">
                    <dt>{text("providerId")}</dt>
                    <dd className="break-all font-mono">{provider.id}</dd>
                  </div>
                  {provider.accountKind ? (
                    <div className="flex min-w-0 flex-wrap items-baseline gap-1">
                      <dt>{text("accountKind")}</dt>
                      <dd className="break-all font-mono">{provider.accountKind}</dd>
                    </div>
                  ) : null}
                </dl>
              </div>
              <div className="flex flex-wrap items-center gap-1.5">
                {provider.clientSecretRequired ? (
                  <Badge variant="outline">{text("clientSecretRequired")}</Badge>
                ) : null}
                <Badge variant="outline">
                  {text("scopesCount", { count: provider.scopes.length })}
                </Badge>
              </div>
            </div>
            {provider.defaultScopes.length > 0 ? (
              <div className="mt-2 flex flex-wrap items-baseline gap-1.5 text-xs">
                <span className="text-[var(--color-on-surface-variant)]">
                  {text("defaultScopes")}
                </span>
                <span className="flex min-w-0 flex-wrap gap-1">
                  {provider.defaultScopes.map((scope) => (
                    <code
                      key={scope}
                      className="break-all rounded-sm bg-[var(--color-surface-container)] px-1 py-0.5 font-mono text-[11px]"
                    >
                      {scope}
                    </code>
                  ))}
                </span>
              </div>
            ) : null}
            {provider.scopes.length === 0 ? (
              <p className="mt-3 text-xs text-[var(--color-on-surface-variant)]">
                {text("emptyScopes")}
              </p>
            ) : (
              <ul className="mt-3 space-y-2">
                {provider.scopes.map((scope) => {
                  const description = scopeDisplayDescription(t, scope);
                  return (
                    <li
                      key={scope.id}
                      className="min-w-0 border-t border-[var(--color-outline-variant)] pt-2 first:border-t-0 first:pt-0"
                    >
                      <div className="flex flex-wrap items-baseline justify-between gap-x-3 gap-y-1">
                        <h4 className="break-words text-sm font-medium">
                          {scopeDisplayName(t, scope)}
                        </h4>
                        <code className="break-all font-mono text-[11px] text-[var(--color-on-surface-variant)]">
                          <span className="sr-only">{text("scopeId")}: </span>
                          {scope.id}
                        </code>
                      </div>
                      {description ? (
                        <p className="mt-1 whitespace-pre-wrap break-words text-xs leading-5 text-[var(--color-on-surface-variant)]">
                          {description}
                        </p>
                      ) : (
                        <p className="mt-1 text-xs text-[var(--color-on-surface-variant)]">
                          {t("capabilityManagement.noDescription")}
                        </p>
                      )}
                    </li>
                  );
                })}
              </ul>
            )}
          </li>
        ))}
      </ul>
    </SurfaceCard>
  );
}
