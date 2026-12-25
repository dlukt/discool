<script lang="ts">
// biome-ignore-all lint/correctness/noUnusedVariables: Svelte template usage isn't detected reliably.
// biome-ignore-all lint/correctness/noUnusedImports: Svelte template usage isn't detected reliably.
import Avatar from '$lib/components/Avatar.svelte'
import Icon from '$lib/components/Icon.svelte'
import MediaImage from '$lib/components/MediaImage.svelte'
import Modal from '$lib/components/Modal.svelte'
import Popover from '$lib/components/Popover.svelte'
import { downloadMedia, needsAuthenticatedFetch } from '$lib/media.svelte'
import { isSafeExternalUrl, renderMessageMarkdown } from './messageMarkdown'
import { formatClockTime, formatMessageTimestamp } from './messageTime'
import type {
  ChatMessage,
  ChatMessageAttachment,
  ChatMessageEmbed,
} from './types'

const EMOJI_PICKER_OPTIONS = ['😀', '😂', '😍', '👍', '🎉', '🔥', '👏', '😢']
const EMBED_THUMBNAIL_PATH =
  /^\/api\/v1\/guilds\/[a-z0-9-]+\/channels\/[a-z0-9-]+\/embed-thumbnails\/[a-z0-9-]+$/

type Anchor = { x: number; y: number }

type Props = {
  message: ChatMessage
  compact?: boolean
  currentUserId?: string | null
  hasManageMessagesPermission?: boolean
  onEditRequest?: (message: ChatMessage) => void
  onDeleteRequest?: (message: ChatMessage) => void
  onReportRequest?: (message: ChatMessage) => void
  onReplyRequest?: (message: ChatMessage) => void
  onReactRequest?: (message: ChatMessage, emoji: string) => void
}

let {
  message,
  compact = false,
  currentUserId = null,
  hasManageMessagesPermission = false,
  onEditRequest,
  onDeleteRequest,
  onReportRequest,
  onReplyRequest,
  onReactRequest,
}: Props = $props()

let timestampLabel = $derived(formatMessageTimestamp(message.createdAt))
let clockLabel = $derived(formatClockTime(message.createdAt))
let isEdited = $derived(message.updatedAt !== message.createdAt)
let hasContent = $derived(message.content.trim().length > 0)
let renderedContent = $derived(
  hasContent ? renderMessageMarkdown(message.content) : '',
)
let isOwnMessage = $derived(
  Boolean(currentUserId && currentUserId === message.authorUserId),
)
let canDeleteMessage = $derived(
  !message.isSystem && (isOwnMessage || hasManageMessagesPermission),
)
let canReportMessage = $derived(!message.isSystem && !isOwnMessage)
let contextMenuAnchor = $state<Anchor | null>(null)
let pickerAnchor = $state<Anchor | null>(null)
let downloadError = $state<string | null>(null)
let imagePreviewAttachment = $state<ChatMessageAttachment | null>(null)

function openContextMenu(anchor: Anchor): void {
  pickerAnchor = null
  contextMenuAnchor = anchor
}

function closeContextMenu(): void {
  contextMenuAnchor = null
}

function openPicker(anchor: Anchor): void {
  contextMenuAnchor = null
  pickerAnchor = anchor
}

function closePicker(): void {
  pickerAnchor = null
}

function closePopovers(): void {
  closeContextMenu()
  closePicker()
}

function formatFileSize(sizeBytes: number): string {
  if (!Number.isFinite(sizeBytes) || sizeBytes <= 0) return '0 B'
  if (sizeBytes < 1024) return `${Math.round(sizeBytes)} B`
  if (sizeBytes < 1024 * 1024) return `${(sizeBytes / 1024).toFixed(1)} KB`
  return `${(sizeBytes / (1024 * 1024)).toFixed(1)} MB`
}

function openImagePreview(attachment: ChatMessageAttachment): void {
  imagePreviewAttachment = attachment
}

function safeEmbedLink(embed: ChatMessageEmbed): string | null {
  if (!isSafeExternalUrl(embed.url)) return null
  return embed.url
}

function safeEmbedThumbnail(embed: ChatMessageEmbed): string | null {
  const thumbnail = embed.thumbnailUrl ?? ''
  return EMBED_THUMBNAIL_PATH.test(thumbnail) ? thumbnail : null
}

function closeImagePreview(): void {
  imagePreviewAttachment = null
}

async function download(attachment: ChatMessageAttachment): Promise<void> {
  downloadError = null
  try {
    await downloadMedia(attachment.url, attachment.originalFilename)
  } catch {
    downloadError = `Could not download ${attachment.originalFilename}.`
  }
}

// Attachment URLs need the session token, which a plain link cannot send.
function handleAttachmentClick(
  event: MouseEvent,
  attachment: ChatMessageAttachment,
): void {
  if (!needsAuthenticatedFetch(attachment.url)) return
  event.preventDefault()
  void download(attachment)
}

function requestEdit(): void {
  if (!isOwnMessage) return
  onEditRequest?.(message)
  closeContextMenu()
}

function requestDelete(): void {
  if (!canDeleteMessage) return
  onDeleteRequest?.(message)
  closeContextMenu()
}

function requestReport(): void {
  if (!canReportMessage) return
  onReportRequest?.(message)
  closeContextMenu()
}

function requestReply(): void {
  onReplyRequest?.(message)
}

function requestReact(event: MouseEvent): void {
  if (contextMenuAnchor) {
    openPicker(contextMenuAnchor)
    return
  }
  const { left, bottom } = (
    event.currentTarget as HTMLElement
  ).getBoundingClientRect()
  openPicker({ x: left, y: bottom + 4 })
}

function requestReactionToggle(emoji: string): void {
  const normalized = emoji.trim()
  if (!normalized) return
  onReactRequest?.(message, normalized)
  closePopovers()
}

function handleRowContextMenu(event: MouseEvent): void {
  event.preventDefault()
  openContextMenu({ x: event.clientX, y: event.clientY })
}

function handleRowKeydown(event: KeyboardEvent): void {
  if (event.key === 'ContextMenu' || (event.shiftKey && event.key === 'F10')) {
    event.preventDefault()
    const { left, top } = (
      event.currentTarget as HTMLElement
    ).getBoundingClientRect()
    openContextMenu({ x: left + 72, y: top + 24 })
    return
  }

  if (event.key === 'Delete') {
    if (!canDeleteMessage) return
    event.preventDefault()
    requestDelete()
  }
}
</script>

{#if message.isSystem}
  <div
    class="px-4 py-1 text-center text-sm text-muted-foreground"
    data-testid={`message-system-${message.id}`}
  >
    {message.content}
  </div>
{:else}
  <div
    class={`group relative min-h-[26px] py-0.5 pr-12 pl-[72px] hover:bg-black/8 focus-visible:-outline-offset-2 ${
      contextMenuAnchor || pickerAnchor ? 'bg-black/8' : ''
    } ${message.optimistic ? 'opacity-60' : ''}`}
    data-testid={`message-row-${message.id}`}
    data-compact={compact}
    role="button"
    aria-label={`Message from ${message.authorDisplayName}`}
    oncontextmenu={handleRowContextMenu}
    onkeydown={handleRowKeydown}
    tabindex="0"
  >
    {#if compact}
      <time
        class="absolute left-0 hidden w-[56px] text-right text-[11px]/[22px] text-muted-foreground select-none group-hover:block"
        datetime={message.createdAt}
        aria-hidden="true"
      >
        {clockLabel}
      </time>
    {:else}
      <Avatar
        name={message.authorDisplayName}
        color={message.authorAvatarColor ?? message.authorRoleColor}
        src={message.authorAvatarUrl}
        size="md"
        class="absolute top-1 left-4"
        data-testid={`message-avatar-${message.id}`}
      />
      <div class="flex items-baseline gap-2 leading-[22px]">
        <span
          class="truncate text-base font-medium"
          style:color={message.authorRoleColor}
          data-testid={`message-author-${message.id}`}
        >
          {message.authorDisplayName}
        </span>
        <time
          class="shrink-0 text-xs text-muted-foreground"
          datetime={message.createdAt}
        >
          {timestampLabel}
        </time>
      </div>
    {/if}

    {#if hasContent}
      <div
        class="message-markdown text-base/[22px]"
        data-testid={`message-content-${message.id}`}
      >
        {@html renderedContent}
      </div>
    {/if}
    {#if isEdited}
      <span
        class="block text-[11px]/4 text-muted-foreground"
        data-testid={`message-edited-${message.id}`}
      >
        (edited)
      </span>
    {/if}

    {#if message.embeds.length > 0}
      <div
        class="mt-1 space-y-1 pb-0.5"
        data-testid={`message-embeds-${message.id}`}
      >
        {#each message.embeds as embed, index (`${embed.id}-${index}`)}
          {const embedHref = $derived(safeEmbedLink(embed))}
          {const thumbnail = $derived(safeEmbedThumbnail(embed))}
          <article
            class="flex max-w-[520px] gap-4 rounded-sm border border-l-4 border-l-white/20 bg-raised px-3 py-3"
            data-testid={`message-embed-card-${message.id}-${index}`}
          >
            <div class="min-w-0 flex-1 space-y-1">
              <p class="truncate text-xs text-muted-foreground">
                {embed.domain}
              </p>
              {#if embedHref}
                <a
                  href={embedHref}
                  target="_blank"
                  rel="noopener noreferrer"
                  class="line-clamp-2 font-semibold text-link hover:underline"
                >
                  {embed.title ?? embed.domain}
                </a>
              {:else}
                <span class="line-clamp-2 font-semibold text-heading">
                  {embed.title ?? embed.domain}
                </span>
              {/if}
              {#if embed.description}
                <p class="line-clamp-3 text-sm">{embed.description}</p>
              {/if}
            </div>
            {#if thumbnail}
              <MediaImage
                src={thumbnail}
                alt={embed.title ?? embed.domain}
                loading="lazy"
                class="size-20 shrink-0 rounded-sm object-cover"
              />
            {/if}
          </article>
        {/each}
      </div>
    {/if}

    {#if message.attachments.length > 0}
      <div
        class="mt-1 space-y-1 pb-0.5"
        data-testid={`message-attachments-${message.id}`}
      >
        {#each message.attachments as attachment, index (`${attachment.id}-${index}`)}
          {#if attachment.isImage}
            <button
              type="button"
              class="block max-w-full overflow-hidden rounded-lg"
              onclick={() => openImagePreview(attachment)}
              aria-label={`Open image ${attachment.originalFilename}`}
              title={`${attachment.originalFilename} · ${formatFileSize(attachment.sizeBytes)}`}
              data-testid={`message-attachment-image-${message.id}-${index}`}
            >
              <MediaImage
                src={attachment.url}
                alt={attachment.originalFilename}
                loading="lazy"
                class="max-h-[350px] max-w-full object-contain sm:max-w-[550px]"
              >
                {#snippet fallback({ failed })}
                  <span
                    class="flex h-40 w-64 items-center justify-center bg-raised px-4 text-sm text-muted-foreground"
                  >
                    {failed ? 'Image unavailable' : 'Loading image…'}
                  </span>
                {/snippet}
              </MediaImage>
            </button>
          {:else}
            <a
              href={attachment.url}
              target="_blank"
              rel="noopener noreferrer"
              download={attachment.originalFilename}
              class="flex max-w-[430px] items-center gap-3 rounded-lg border bg-raised p-3 hover:bg-white/8"
              onclick={(event) => handleAttachmentClick(event, attachment)}
              data-testid={`message-attachment-file-${message.id}-${index}`}
            >
              <Icon name="file" class="size-8 text-mention" />
              <span class="min-w-0 flex-1 leading-tight">
                <span class="block truncate text-link">
                  {attachment.originalFilename}
                </span>
                <span class="text-xs text-muted-foreground">
                  {formatFileSize(attachment.sizeBytes)}
                </span>
              </span>
              <Icon name="download" class="size-5 text-muted-foreground" />
            </a>
          {/if}
        {/each}
        {#if downloadError}
          <p class="text-sm text-danger" role="alert">{downloadError}</p>
        {/if}
      </div>
    {/if}

    {#if message.reactions.length > 0}
      <div
        class="mt-1 flex flex-wrap gap-1 pb-0.5"
        data-testid={`message-reaction-badges-${message.id}`}
      >
        {#each message.reactions as reaction, index (`${reaction.emoji}-${index}`)}
          <button
            type="button"
            class={`inline-flex h-7 items-center gap-1.5 rounded-lg border px-2 text-base ${
              reaction.reacted
                ? 'border-primary bg-primary/25 text-heading'
                : 'border-transparent bg-white/7 text-foreground hover:border-white/20 hover:bg-white/10'
            }`}
            onclick={() => requestReactionToggle(reaction.emoji)}
            aria-label={`Toggle reaction ${reaction.emoji}`}
            aria-pressed={reaction.reacted}
            data-testid={`message-reaction-badge-${message.id}-${index}`}
          >
            <span>{reaction.emoji}</span>
            <span class="text-sm font-medium tabular-nums">{reaction.count}</span>
          </button>
        {/each}
      </div>
    {/if}

    <div
      class={`absolute -top-4 right-4 z-10 items-center rounded-lg border bg-raised p-0.5 shadow-md ${
        pickerAnchor ? 'flex' : 'hidden group-focus-within:flex group-hover:flex'
      }`}
      data-testid={`message-action-bar-${message.id}`}
    >
      <button
        type="button"
        class="icon-btn"
        onclick={requestReact}
        aria-label="React to message"
        title="Add reaction"
        aria-haspopup="dialog"
        aria-expanded={pickerAnchor !== null}
        data-testid={`message-react-button-${message.id}`}
      >
        <Icon name="emoji" />
      </button>
      {#if onReplyRequest}
        <button
          type="button"
          class="icon-btn"
          onclick={requestReply}
          aria-label="Reply to message"
          title="Reply"
        >
          <Icon name="reply" />
        </button>
      {/if}
      {#if isOwnMessage}
        <button
          type="button"
          class="icon-btn"
          onclick={requestEdit}
          aria-label="Edit message"
          title="Edit"
        >
          <Icon name="edit" />
        </button>
      {/if}
      {#if canReportMessage}
        <button
          type="button"
          class="icon-btn"
          onclick={requestReport}
          aria-label="Report message"
          title="Report"
        >
          <Icon name="flag" />
        </button>
      {/if}
      {#if canDeleteMessage}
        <button
          type="button"
          class="icon-btn hover:text-danger"
          onclick={requestDelete}
          aria-label="Delete message"
          title="Delete"
        >
          <Icon name="trash" />
        </button>
      {/if}
    </div>
  </div>

  {#if contextMenuAnchor}
    <Popover
      x={contextMenuAnchor.x}
      y={contextMenuAnchor.y}
      label="Message actions"
      testid={`message-context-menu-${message.id}`}
      onclose={closeContextMenu}
    >
      <button
        type="button"
        class="menu-item"
        role="menuitem"
        onclick={requestReact}
      >
        React <Icon name="emoji" class="size-4.5" />
      </button>
      {#if isOwnMessage}
        <button
          type="button"
          class="menu-item"
          role="menuitem"
          onclick={requestEdit}
        >
          Edit <Icon name="edit" class="size-4.5" />
        </button>
      {/if}
      {#if canReportMessage}
        <button
          type="button"
          class="menu-item menu-item-danger"
          role="menuitem"
          onclick={requestReport}
        >
          Report <Icon name="flag" class="size-4.5" />
        </button>
      {/if}
      {#if canDeleteMessage}
        <button
          type="button"
          class="menu-item menu-item-danger"
          role="menuitem"
          onclick={requestDelete}
        >
          Delete message <Icon name="trash" class="size-4.5" />
        </button>
      {/if}
    </Popover>
  {/if}

  {#if pickerAnchor}
    <Popover
      x={pickerAnchor.x}
      y={pickerAnchor.y}
      role="dialog"
      label="Emoji picker"
      class="p-2"
      testid={`message-reaction-picker-${message.id}`}
      onclose={closePicker}
    >
      <div class="grid grid-cols-4 gap-1">
        {#each EMOJI_PICKER_OPTIONS as emoji, index (`${emoji}-${index}`)}
          <button
            type="button"
            class="size-10 rounded-lg text-2xl/none hover:bg-white/10"
            onclick={() => requestReactionToggle(emoji)}
            aria-label={`React with ${emoji}`}
            data-testid={`message-reaction-picker-option-${message.id}-${index}`}
          >
            {emoji}
          </button>
        {/each}
      </div>
    </Popover>
  {/if}

  {#if imagePreviewAttachment}
    {const attachment = $derived(imagePreviewAttachment)}
    <Modal
      title={attachment.originalFilename}
      label="Attachment preview"
      description={formatFileSize(attachment.sizeBytes)}
      size="lg"
      testid={`message-image-preview-${message.id}`}
      onclose={closeImagePreview}
    >
      <MediaImage
        src={attachment.url}
        alt={attachment.originalFilename}
        class="mx-auto max-h-[65dvh] max-w-full rounded-sm object-contain"
      />
      {#snippet footer()}
        <a
          href={attachment.url}
          target="_blank"
          rel="noopener noreferrer"
          download={attachment.originalFilename}
          class="btn btn-primary hover:bg-[#4752c4]"
          onclick={(event) => handleAttachmentClick(event, attachment)}
        >
          <Icon name="download" class="size-4.5" /> Download
        </a>
      {/snippet}
    </Modal>
  {/if}
{/if}
