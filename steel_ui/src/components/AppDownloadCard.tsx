import { FormattedMessage } from "react-intl";

import { useAppDownloads } from "@/api/downloads";
import { DownloadApp } from "@/components/DownloadApp";
import { Card, CardContent, CardHeader, CardTitle } from "@/components/ui/card";
import { can } from "@/lib/environment";

/**
 * The app, to install on the machine that will run the race — beside the race-machine card,
 * which says the race is taken from there. Nothing where `DownloadApp` would draw nothing.
 */
export function AppDownloadCard() {
  const downloads = useAppDownloads();
  if (!can.offerTheApp() || !Array.isArray(downloads.data) || downloads.data.length === 0) return null;
  return (
    <Card className="text-center">
      <CardHeader>
        <CardTitle>
          <FormattedMessage defaultMessage="Download the app" description="Heading of the card offering the app's builds" />
        </CardTitle>
      </CardHeader>
      <CardContent className="flex flex-1 items-center justify-center">
        <DownloadApp centered />
      </CardContent>
    </Card>
  );
}
