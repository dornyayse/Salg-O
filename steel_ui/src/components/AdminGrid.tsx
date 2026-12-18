import { useCallback, useMemo, type ComponentProps } from "react";
import { useIntl } from "react-intl";

import type { AdminGridList } from "@/api/grid";
import { DataGrid } from "@/components/DataGrid/DataGrid";

/**
 * One of the administrators' lists — users, organisations, races — in the shared grid, read-only:
 * the search, filters, column chooser and pages every grid has, over
 * `/api/super-admin/grid/{list}/query`. The server names its columns in English
 * (`super_admin_http::admin_grid_columns`), translated here as the register's are.
 */
export function AdminGrid({
  list,
  ...rest
}: { list: AdminGridList } & Pick<
  ComponentProps<typeof DataGrid>,
  "defaultSort" | "renderValue" | "rowExtra" | "rowActions"
>) {
  const intl = useIntl();
  const labels: Record<string, string> = useMemo(
    () => ({
      Person: intl.formatMessage({ defaultMessage: "Person", description: "Admin grid column: who" }),
      Email: intl.formatMessage({ defaultMessage: "Email", description: "Admin grid column: email address" }),
      Organisations: intl.formatMessage({ defaultMessage: "Organisations", description: "Admin grid column: how many organisations somebody belongs to" }),
      Events: intl.formatMessage({ defaultMessage: "Races", description: "Admin grid column: how many races somebody has a role on" }),
      "First seen": intl.formatMessage({ defaultMessage: "First seen", description: "Admin grid column: when steel first saw somebody" }),
      "Last change": intl.formatMessage({ defaultMessage: "Last change", description: "Admin grid column: when somebody's details last changed" }),
      Administrator: intl.formatMessage({ defaultMessage: "Administrator", description: "Admin grid column: whether somebody administers the deployment" }),
      "From configuration": intl.formatMessage({ defaultMessage: "From configuration", description: "Admin grid value: an administrator by the deployment's configuration" }),
      "Granted here": intl.formatMessage({ defaultMessage: "Granted here", description: "Admin grid value: an administrator made one on this page" }),
      No: intl.formatMessage({ defaultMessage: "No", description: "Admin grid value: not an administrator" }),
      "Not signed in yet": intl.formatMessage({ defaultMessage: "Not signed in yet", description: "Admin grid column: an account nobody has signed in with" }),
      UID: intl.formatMessage({ defaultMessage: "UID", description: "Admin grid column: the account's id" }),
      Name: intl.formatMessage({ defaultMessage: "Name", description: "Admin grid column: a club's or race's name" }),
      "Short name": intl.formatMessage({ defaultMessage: "Short name", description: "Admin grid column: a club's short name" }),
      Address: intl.formatMessage({ defaultMessage: "Address", description: "Admin grid column: the name in a club's or race's web address" }),
      Visibility: intl.formatMessage({ defaultMessage: "Visibility", description: "Admin grid column: public or private" }),
      Public: intl.formatMessage({ defaultMessage: "Public", description: "Admin grid value: visible to everybody" }),
      Private: intl.formatMessage({ defaultMessage: "Private", description: "Admin grid value: visible to its members only" }),
      Members: intl.formatMessage({ defaultMessage: "Members", description: "Admin grid column: how many members" }),
      Invited: intl.formatMessage({ defaultMessage: "Invited", description: "Admin grid column: how many invitations are open" }),
      "Requests to join": intl.formatMessage({ defaultMessage: "Requests to join", description: "Admin grid column: how many asked to join a club" }),
      "My role": intl.formatMessage({ defaultMessage: "My role", description: "Admin grid column: the administrator's own role there" }),
      Owner: intl.formatMessage({ defaultMessage: "Owner", description: "Admin grid value: role" }),
      Admin: intl.formatMessage({ defaultMessage: "Admin", description: "Admin grid value: club role" }),
      Staff: intl.formatMessage({ defaultMessage: "Staff", description: "Admin grid value: club role" }),
      Member: intl.formatMessage({ defaultMessage: "Member", description: "Admin grid value: club role" }),
      Manager: intl.formatMessage({ defaultMessage: "Manager", description: "Admin grid value: race role" }),
      Timekeeper: intl.formatMessage({ defaultMessage: "Timekeeper", description: "Admin grid value: race role" }),
      Viewer: intl.formatMessage({ defaultMessage: "Viewer", description: "Admin grid value: race role" }),
      "Not a member": intl.formatMessage({ defaultMessage: "Not a member", description: "Admin grid value: the administrator holds no role there" }),
      "Race day": intl.formatMessage({ defaultMessage: "Race day", description: "Admin grid column: the day a race is run" }),
      "Club grants": intl.formatMessage({ defaultMessage: "Club grants", description: "Admin grid column: how many clubs were given a role on a race" }),
      "Last worked on": intl.formatMessage({ defaultMessage: "Last worked on", description: "Admin grid column: when a race was last changed" }),
    }),
    [intl],
  );
  const translate = useCallback((message: string) => labels[message] ?? message, [labels]);
  return (
    <DataGrid
      source={{ kind: "admin", list, eventId: "" }}
      can={{ manage: false, record: false, administer: false }}
      translate={translate}
      selectable={false}
      canAdd={false}
      showRecent={false}
      {...rest}
    />
  );
}
