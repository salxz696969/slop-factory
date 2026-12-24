import { Link } from "@tanstack/react-router";
import { T, useGT } from "gt-react";
import type { ReactNode } from "react";

import { Button } from "../ui/button";
import { AccountPriorityRow } from "./AccountPriorityRow";
import { ConnectionsSettings } from "./ConnectionsSettings";
import { SettingsPageContainer, SettingsRow, SettingsSection } from "./settingsLayout";
import { useSearchableSetting } from "./settingsSearch";

/** All of Settings while the other pages are hidden: what a source change cannot do. */
export function AccountsAndDevicesSettings({
  children,
}: {
  /** The provider accounts. */
  readonly children: ReactNode;
}) {
  const gt = useGT();
  const setting = useSearchableSetting();
  return (
    <SettingsPageContainer>
      {children}
      <SettingsSection id="usage-limits" title={gt`Usage limits`}>
        <AccountPriorityRow />
      </SettingsSection>
      <ConnectionsSettings view="access" />
      <SettingsSection id="legal" title={gt`Legal`}>
        <SettingsRow
          {...setting("open-source-licenses")}
          description={gt`Notices for dependencies, assets, and optional tools used by Slop Factory.`}
          control={
            <Button
              render={<Link to="/settings/open-source-licenses" />}
              size="sm"
              variant="outline"
            >
              <T>View licenses</T>
            </Button>
          }
        />
      </SettingsSection>
    </SettingsPageContainer>
  );
}
