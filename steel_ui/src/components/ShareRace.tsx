import { CheckIcon, CopyIcon, DownloadIcon, MailIcon, Share2Icon } from "lucide-react";
import { useState } from "react";
import { FormattedMessage, useIntl } from "react-intl";

import { Button } from "@/components/ui/button";
import { can } from "@/lib/environment";

/**
 * Sharing something with a public page (`page`, else `{base}/info`): its link, the usual places
 * to send it, and its pictures at `{base}/preview.png` for Instagram, which shows no previews in
 * its feed — an organisation, a person. Messengers draw the preview from the page's own head
 * (`steel_online/src/seo.rs`), so a button here only hands over the address. Only where the page
 * is on the deployment's address (`can.sharePublicLinks()`).
 */
export function SharePanel({ name, base, text, page }: { name: string; base: string; text: string; page?: string }) {
  const intl = useIntl();
  const [copied, setCopied] = useState(false);
  if (!can.sharePublicLinks()) return null;

  const url = `${window.location.origin}${page ?? `${base}/info`}`;
  const picture = (size: "og" | "square" | "story", download = false) =>
    `${base}/preview.png?size=${size}${download ? "&download=1" : ""}`;
  const native = typeof navigator !== "undefined" && typeof navigator.share === "function";

  const copy = async () => {
    await navigator.clipboard.writeText(url);
    setCopied(true);
    window.setTimeout(() => setCopied(false), 2000);
  };
  const external = (href: string) => ({ href, target: "_blank", rel: "noreferrer noopener" });

  return (
    <section className="grid gap-4 rounded-lg border p-4">
      <h2 className="flex items-center gap-2 text-sm font-semibold">
        <Share2Icon className="size-4" aria-hidden />
        <FormattedMessage defaultMessage="Share" description="Competition page: heading of the sharing panel" />
      </h2>
      <div className="grid gap-4 sm:grid-cols-[minmax(0,1fr)_minmax(0,1.2fr)]">
        {/* What the link will look like where it is shared. */}
        <img
          src={picture("og")}
          alt={intl.formatMessage(
            { defaultMessage: "The picture shown with a link to {name}", description: "Alt text of a race's link preview picture" },
            { name },
          )}
          width={1200}
          height={630}
          loading="lazy"
          className="aspect-[1200/630] w-full rounded-md border object-cover"
        />
        <div className="grid content-start gap-2">
          <div className="flex flex-wrap gap-2">
            {native ? (
              <Button
                type="button"
                size="sm"
                onClick={() => void navigator.share({ title: name, text, url }).catch(() => undefined)}
              >
                <Share2Icon aria-hidden />
                <FormattedMessage defaultMessage="Share…" description="Competition page: opens the device's own share sheet" />
              </Button>
            ) : null}
            <Button type="button" size="sm" variant="outline" onClick={() => void copy()}>
              {copied ? <CheckIcon aria-hidden /> : <CopyIcon aria-hidden />}
              {copied ? (
                <FormattedMessage defaultMessage="Copied" description="Competition page: the link was copied" />
              ) : (
                <FormattedMessage defaultMessage="Copy link" description="Competition page: copies the race's address" />
              )}
            </Button>
          </div>
          <div className="flex flex-wrap gap-2">
            <Button asChild size="sm" variant="outline">
              <a {...external(`https://www.facebook.com/sharer/sharer.php?u=${encodeURIComponent(url)}`)}>Facebook</a>
            </Button>
            <Button asChild size="sm" variant="outline">
              <a {...external(`https://wa.me/?text=${encodeURIComponent(`${text} ${url}`)}`)}>WhatsApp</a>
            </Button>
            <Button asChild size="sm" variant="outline">
              <a {...external(`https://t.me/share/url?url=${encodeURIComponent(url)}&text=${encodeURIComponent(text)}`)}>Telegram</a>
            </Button>
            <Button asChild size="sm" variant="outline">
              <a {...external(`https://x.com/intent/post?url=${encodeURIComponent(url)}&text=${encodeURIComponent(text)}`)}>X</a>
            </Button>
            <Button asChild size="sm" variant="outline">
              <a href={`mailto:?subject=${encodeURIComponent(text)}&body=${encodeURIComponent(url)}`}>
                <MailIcon aria-hidden />
                <FormattedMessage defaultMessage="Email" description="Competition page: share the race by email" />
              </a>
            </Button>
          </div>
          <p className="pt-2 text-sm font-medium">
            <FormattedMessage defaultMessage="Pictures for Instagram" description="Competition page: heading over the downloadable pictures" />
          </p>
          <p className="text-xs text-muted-foreground">
            <FormattedMessage
              defaultMessage="Instagram shows no link previews in posts. Post one of these, and put the link in your bio or on a story's link sticker."
              description="Competition page: how to share a race on Instagram"
            />
          </p>
          <div className="flex flex-wrap gap-2">
            <Button asChild size="sm" variant="outline">
              <a href={picture("square", true)} download>
                <DownloadIcon aria-hidden />
                <FormattedMessage defaultMessage="Post (square)" description="Competition page: downloads the 1080×1080 picture" />
              </a>
            </Button>
            <Button asChild size="sm" variant="outline">
              <a href={picture("story", true)} download>
                <DownloadIcon aria-hidden />
                <FormattedMessage defaultMessage="Story (tall)" description="Competition page: downloads the 1080×1920 picture" />
              </a>
            </Button>
          </div>
        </div>
      </div>
    </section>
  );
}
