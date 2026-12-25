<script lang="ts">
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import { goto, Router, replace } from '@mateothegreat/svelte5-router'
import { onMount, untrack } from 'svelte'
import { ApiError, getInstanceStatus, type InstanceStatus } from '$lib/api'

// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import MediaImage from '$lib/components/MediaImage.svelte'
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import SetupPage from '$lib/components/SetupPage.svelte'
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import ToastViewport from '$lib/components/ToastViewport.svelte'
import { channelState } from '$lib/features/channel/channelStore.svelte'
import { clearDrafts } from '$lib/features/chat/drafts'
import { dmState } from '$lib/features/dm/dmStore.svelte'
import {
  getInviteMetadata,
  joinGuildByInvite,
} from '$lib/features/guild/guildApi'
import { guildState } from '$lib/features/guild/guildStore.svelte'
import type { InviteMetadata } from '$lib/features/guild/types'
import { blockState } from '$lib/features/identity/blockStore.svelte'
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import CrossInstanceJoinPrompt from '$lib/features/identity/CrossInstanceJoinPrompt.svelte'
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import IdentityRecoveryView from '$lib/features/identity/IdentityRecoveryView.svelte'
import { identityState } from '$lib/features/identity/identityStore.svelte'
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import LoginView from '$lib/features/identity/LoginView.svelte'
import {
  getLastLocation,
  isRecoveryNudgeDismissed,
  saveLastLocation,
  saveLastViewedChannel,
  saveRecoveryNudgeDismissed,
} from '$lib/features/identity/navigationState'
// biome-ignore lint/correctness/noUnusedImports: Used in Svelte markup; Biome doesn't detect template usage.
import RecoveryPrompt from '$lib/features/identity/RecoveryPrompt.svelte'
import { presenceState } from '$lib/features/members/presenceStore.svelte'
import { clearMedia } from '$lib/media.svelte'
import { currentRoute } from './routes/currentRoute.svelte'
import {
  createAuthenticatedRoutes,
  isPersistableLocation,
  parsePersistedChannelLocation,
  resolveInitialLocation,
} from './routes/routes'

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let loading = $state(true)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let errorMessage = $state<string | null>(null)
let status = $state<InstanceStatus | null>(null)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let reRegistering = $state(false)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let showIdentityRecovery = $state(false)
let initialRouteResolved = $state(false)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let shellBootstrapping = $state(true)

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
const loadShell = () => import('$lib/features/shell/ShellRoute.svelte')

const INVALID_INVITE_MESSAGE = 'This invite link is invalid or has expired'
const BANNED_INVITE_MESSAGE = 'You are banned from this guild'
const UNREACHABLE_INVITE_MESSAGE =
  "This instance is currently unreachable. Your invite link will work when it's back online."

function readRecoveryTokenFromLocation(): string | null {
  if (typeof window === 'undefined') return null
  const token = new URLSearchParams(window.location.search)
    .get('recovery_token')
    ?.trim()
  return token || null
}

type InviteLocationContext = {
  inviteCode: string | null
  guildNameHint: string | null
}

function readInviteContextFromLocation(): InviteLocationContext {
  if (typeof window === 'undefined') {
    return { inviteCode: null, guildNameHint: null }
  }
  const params = new URLSearchParams(window.location.search)
  let inviteCode: string | null = null
  const inviteMatch = window.location.pathname.match(/^\/invite\/([^/]+)$/)
  if (inviteMatch?.[1]) {
    inviteCode = decodeURIComponent(inviteMatch[1]).trim() || null
  }
  if (!inviteCode) {
    inviteCode = params.get('invite')?.trim() || null
  }
  const guildNameHint =
    params.get('guild_name')?.trim() || params.get('guild')?.trim() || null
  return { inviteCode, guildNameHint }
}

function mapInviteErrorMessage(err: unknown): string {
  if (err instanceof ApiError) {
    // Comes as a VALIDATION_ERROR too, so it has to be told apart by its text.
    if (err.message === BANNED_INVITE_MESSAGE) return BANNED_INVITE_MESSAGE
    if (
      err.message === INVALID_INVITE_MESSAGE ||
      err.code === 'VALIDATION_ERROR' ||
      err.code === 'NOT_FOUND'
    ) {
      return INVALID_INVITE_MESSAGE
    }
    return UNREACHABLE_INVITE_MESSAGE
  }
  return UNREACHABLE_INVITE_MESSAGE
}

const initialInviteContext = readInviteContextFromLocation()
let inviteCode = $state<string | null>(initialInviteContext.inviteCode)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let inviteGuildNameHint = $state<string | null>(
  initialInviteContext.guildNameHint,
)
let inviteMetadata = $state<InviteMetadata | null>(null)
let inviteLoading = $state(false)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let inviteErrorMessage = $state<string | null>(null)
let inviteJoining = $state(false)
let inviteJoinErrorMessage = $state<string | null>(null)
let inviteJoinAttemptedForCode = $state<string | null>(null)
let inviteWelcomeAcceptedForCode = $state<string | null>(null)
let shouldShowInviteWelcomeGate = $derived(
  Boolean(
    inviteCode &&
      inviteMetadata?.welcomeScreen.enabled &&
      inviteWelcomeAcceptedForCode !== inviteCode,
  ),
)

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let showRecoveryNudge = $derived(
  Boolean(
    identityState.session &&
      !identityState.recoveryEmailLoading &&
      !identityState.recoveryNudgeDismissed &&
      !isRecoveryNudgeDismissed(identityState.session.user.id) &&
      !identityState.recoveryEmailStatus?.associated,
  ),
)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let recoveryToken = $state(readRecoveryTokenFromLocation())

let isAdminUser = $derived(
  Boolean(
    status?.admin &&
      identityState.session &&
      status.admin.username === identityState.session.user.username,
  ),
)
// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
let authenticatedRoutes = $derived(createAuthenticatedRoutes(isAdminUser))

$effect(() => {
  if (typeof window === 'undefined') return
  const syncLocationState = () => {
    recoveryToken = readRecoveryTokenFromLocation()
    const nextInviteContext = readInviteContextFromLocation()
    const inviteChanged = inviteCode !== nextInviteContext.inviteCode
    inviteCode = nextInviteContext.inviteCode
    inviteGuildNameHint = nextInviteContext.guildNameHint
    if (inviteChanged) {
      inviteMetadata = null
      inviteLoading = false
      inviteErrorMessage = null
      inviteJoining = false
      inviteJoinErrorMessage = null
      inviteJoinAttemptedForCode = null
      inviteWelcomeAcceptedForCode = null
    }
  }
  syncLocationState()
  window.addEventListener('popstate', syncLocationState)
  return () => window.removeEventListener('popstate', syncLocationState)
})

$effect(() => {
  if (!status?.initialized || !inviteCode) {
    inviteLoading = false
    if (!inviteCode) {
      inviteMetadata = null
      inviteErrorMessage = null
      inviteJoining = false
      inviteJoinErrorMessage = null
      inviteJoinAttemptedForCode = null
    }
    return
  }

  let active = true
  const code = inviteCode
  inviteLoading = true
  inviteErrorMessage = null
  void getInviteMetadata(code)
    .then((metadata) => {
      if (!active || inviteCode !== code) return
      inviteMetadata = metadata
      inviteGuildNameHint = metadata.guildName
      inviteErrorMessage = null
    })
    .catch((err) => {
      if (!active || inviteCode !== code) return
      inviteMetadata = null
      inviteErrorMessage = mapInviteErrorMessage(err)
    })
    .finally(() => {
      if (!active || inviteCode !== code) return
      inviteLoading = false
    })

  return () => {
    active = false
  }
})

$effect(() => {
  if (
    !status?.initialized ||
    !identityState.session ||
    !inviteCode ||
    !inviteMetadata ||
    shouldShowInviteWelcomeGate ||
    inviteLoading ||
    inviteJoining
  ) {
    return
  }
  if (inviteJoinAttemptedForCode === inviteCode && inviteJoinErrorMessage) {
    return
  }

  void joinInvitedGuild(inviteCode)
})

/**
 * Runs outside the effect that starts it. The effect reads the state set here,
 * so it runs again right away, and a cleanup would cancel the join.
 */
async function joinInvitedGuild(code: string): Promise<void> {
  inviteJoining = true
  inviteJoinErrorMessage = null
  inviteJoinAttemptedForCode = code

  try {
    const joined = await joinGuildByInvite(code)
    if (inviteCode !== code) return
    await guildState.loadGuilds(true)
    if (inviteCode !== code) return
    inviteCode = null
    inviteMetadata = null
    inviteGuildNameHint = null
    inviteErrorMessage = null
    inviteJoining = false
    inviteJoinErrorMessage = null
    inviteJoinAttemptedForCode = null
    inviteWelcomeAcceptedForCode = null
    // replace: going back to the invite would only join and end up here again.
    replace(`/${joined.guildSlug}/${joined.defaultChannelSlug}`)
  } catch (err) {
    if (inviteCode !== code) return
    inviteJoinErrorMessage = mapInviteErrorMessage(err)
    inviteJoining = false
  }
}

$effect(() => {
  if (identityState.session) return
  // The store clears (e.g. dmState.clearAll's unconditional version bump) read
  // and write state this effect must not track, or it loops forever
  // (effect_update_depth_exceeded). Untrack so this effect only depends on the
  // session guard above.
  untrack(() => {
    guildState.clear()
    channelState.clear()
    dmState.clearAll()
    blockState.clearAll()
    clearMedia()
    clearDrafts()
    // Otherwise the next sign-in starts out on the previous user's route.
    currentRoute.route = null
    initialRouteResolved = false
    shellBootstrapping = true
  })
})

$effect(() => {
  const userId = identityState.session?.user.id ?? null
  void blockState.initialize(userId)
})

$effect(() => {
  const blockVersion = blockState.version
  void blockVersion
  dmState.refreshVisibleConversations()
})

$effect(() => {
  if (
    !identityState.session ||
    typeof window === 'undefined' ||
    // Read untracked: we write initialRouteResolved below, and reading it
    // tracked would re-run this effect, whose cleanup cancels the dismiss
    // timer — leaving shellBootstrapping stuck on ("Loading workspace…").
    untrack(() => initialRouteResolved) ||
    inviteCode
  )
    return

  shellBootstrapping = true
  const targetPath = resolveInitialLocation(
    window.location.pathname,
    getLastLocation(),
  )
  if (targetPath !== window.location.pathname) {
    goto(targetPath)
  }

  initialRouteResolved = true
  const timer = window.setTimeout(() => {
    shellBootstrapping = false
  }, 120)
  return () => window.clearTimeout(timer)
})

$effect(() => {
  if (!identityState.session || typeof window === 'undefined' || isAdminUser)
    return
  if (window.location.pathname.startsWith('/admin')) {
    goto('/')
  }
})

$effect(() => {
  const token = identityState.session?.token ?? null
  presenceState.ensureConnected(token)
})

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function handleShellRouteResolved(path: string): void {
  if (!identityState.session) return
  if (!isPersistableLocation(path)) return
  saveLastLocation(path)
  const channelLocation = parsePersistedChannelLocation(path)
  if (!channelLocation) return
  saveLastViewedChannel(channelLocation.guild, channelLocation.channel)
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function handleOpenSettings(): void {
  goto('/settings')
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function handleDismissRecoveryNudge(): void {
  const userId = identityState.session?.user.id
  if (userId) saveRecoveryNudgeDismissed(userId)
  identityState.dismissRecoveryNudge()
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function handleRetryInviteJoin(): void {
  inviteJoinErrorMessage = null
  inviteJoinAttemptedForCode = null
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function handleDismissInviteFlow(): void {
  inviteCode = null
  inviteMetadata = null
  inviteGuildNameHint = null
  inviteLoading = false
  inviteErrorMessage = null
  inviteJoining = false
  inviteJoinErrorMessage = null
  inviteJoinAttemptedForCode = null
  inviteWelcomeAcceptedForCode = null
  goto('/')
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function handleAcceptInviteWelcome(): void {
  if (!inviteCode) return
  inviteWelcomeAcceptedForCode = inviteCode
}

async function loadStatus() {
  loading = true
  errorMessage = null
  try {
    status = await getInstanceStatus()
    if (status.initialized) {
      await identityState.initialize()
    }
  } catch (err) {
    status = null
    if (err instanceof ApiError) {
      errorMessage = err.message
    } else if (err instanceof Error) {
      errorMessage = err.message
    } else {
      errorMessage = 'Could not connect to the server. Is it running?'
    }
  } finally {
    loading = false
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function handleRecoveryPromptRecover() {
  showIdentityRecovery = true
}

onMount(() => {
  void loadStatus()
})
</script>

{#if loading}
  <main class="auth-page">
    <p class="text-center text-sm text-muted-foreground">Loading...</p>
  </main>
{:else if errorMessage}
  <main class="auth-page">
    <div class="auth-card space-y-4">
      <p class="text-sm text-danger">{errorMessage}</p>
      <button
        type="button"
        class="btn btn-primary w-full"
        onclick={() => void loadStatus()}
      >
        Retry
      </button>
    </div>
  </main>
{:else if status && !status.initialized}
  <SetupPage oncomplete={() => void loadStatus()} />
{:else if status && status.initialized && identityState.session && inviteCode}
  <main class="auth-page">
    <div class="auth-card space-y-4">
      {#if inviteLoading}
        <p class="text-sm text-muted-foreground">Checking invite…</p>
      {:else if inviteErrorMessage}
        <p class="text-sm text-danger">{inviteErrorMessage}</p>
        <button
          type="button"
          class="btn btn-secondary w-full"
          onclick={handleDismissInviteFlow}
        >
          Continue to app
        </button>
      {:else if inviteJoinErrorMessage}
        <p class="text-sm text-danger">{inviteJoinErrorMessage}</p>
        <div class="flex gap-2">
          <button
            type="button"
            class="btn btn-primary flex-1"
            onclick={handleRetryInviteJoin}
          >
            Retry join
          </button>
          <button
            type="button"
            class="btn btn-secondary flex-1"
            onclick={handleDismissInviteFlow}
          >
            Cancel
          </button>
        </div>
      {:else if shouldShowInviteWelcomeGate}
        <h1 class="text-lg font-semibold text-foreground">
          {inviteMetadata?.welcomeScreen.title ?? 'Welcome'}
        </h1>
        {#if inviteMetadata?.welcomeScreen.rules}
          <p class="whitespace-pre-wrap text-sm text-muted-foreground">
            {inviteMetadata.welcomeScreen.rules}
          </p>
        {:else}
          <p class="text-sm text-muted-foreground">
            Please accept and continue to enter this guild.
          </p>
        {/if}
        <div class="flex gap-2">
          <button
            type="button"
            class="btn btn-primary flex-1"
            onclick={handleAcceptInviteWelcome}
          >
            {inviteMetadata?.welcomeScreen.acceptLabel ?? 'Accept & Continue'}
          </button>
          <button
            type="button"
            class="btn btn-secondary flex-1"
            onclick={handleDismissInviteFlow}
          >
            Cancel
          </button>
        </div>
      {:else}
        <div class="flex items-center gap-3">
          {#if inviteMetadata?.guildIconUrl}
            <MediaImage
              src={inviteMetadata.guildIconUrl}
              alt="Guild icon"
              class="size-10 rounded-xl object-cover"
            />
          {/if}
          <div class="space-y-1">
            <p class="text-sm font-medium text-foreground">
              Joining {inviteMetadata?.guildName ?? inviteGuildNameHint ?? 'guild'}…
            </p>
            <p class="text-xs text-muted-foreground">
              Preparing your channel view.
            </p>
          </div>
        </div>
        <div class="h-2 w-full animate-pulse rounded bg-muted"></div>
      {/if}
    </div>
  </main>
{:else if status && status.initialized && identityState.session}
  {#if shellBootstrapping}
    <main class="auth-page">
      <div class="auth-card space-y-4 max-w-2xl">
        <p class="text-sm text-muted-foreground">Loading workspace...</p>
        <div class="h-2 w-full animate-pulse rounded bg-muted"></div>
        <div class="h-2 w-11/12 animate-pulse rounded bg-muted"></div>
        <div class="h-2 w-4/5 animate-pulse rounded bg-muted"></div>
      </div>
    </main>
  {:else}
    <Router routes={authenticatedRoutes} />
    {#await loadShell() then { default: Shell }}
      {#if currentRoute.route}
        <Shell
          route={currentRoute.route}
          mode={currentRoute.mode}
          isAdmin={isAdminUser}
          displayName={identityState.session.user.displayName}
          showRecoveryNudge={showRecoveryNudge}
          onOpenSettings={handleOpenSettings}
          onDismissRecoveryNudge={handleDismissRecoveryNudge}
          onLogout={() => identityState.logout()}
          onRouteResolved={handleShellRouteResolved}
        />
      {/if}
    {/await}
  {/if}
{:else if status && status.initialized && identityState.identityCorrupted}
  {#if showIdentityRecovery || recoveryToken}
    <IdentityRecoveryView
      token={recoveryToken}
      oncleartoken={() => {
        recoveryToken = readRecoveryTokenFromLocation()
      }}
      oncancel={async () => {
        showIdentityRecovery = false
        await identityState.clear()
      }}
    />
  {:else}
    <RecoveryPrompt
      onstartfresh={() => identityState.clear()}
      onrecover={handleRecoveryPromptRecover}
    />
  {/if}
{:else if status && status.initialized && identityState.identityNotRegistered && !reRegistering}
  <CrossInstanceJoinPrompt
    guildName={inviteMetadata?.guildName ?? inviteGuildNameHint}
    guildIconUrl={inviteMetadata?.guildIconUrl ?? null}
    inviteContextInvalid={Boolean(inviteCode) && Boolean(inviteErrorMessage)}
    username={identityState.identity?.username ?? ''}
    displayName={identityState.identity?.username ?? ''}
    avatarColor={identityState.identity?.avatarColor ?? null}
    joining={identityState.crossInstanceJoining}
    errorMessage={identityState.crossInstanceJoinError ?? inviteErrorMessage}
    onconfirm={() => void identityState.authenticateCrossInstance()}
    onusedifferentname={() => {
      identityState.identityNotRegistered = false
      identityState.crossInstanceJoinError = null
      reRegistering = true
    }}
  />
{:else if status && status.initialized && reRegistering}
  <LoginView
    mode="reregister"
    inviteGuildName={inviteMetadata?.guildName ?? inviteGuildNameHint}
    inviteGuildIconUrl={inviteMetadata?.guildIconUrl ?? null}
    inviteErrorMessage={inviteErrorMessage}
    oncomplete={() => {
      reRegistering = false
      showIdentityRecovery = false
      if (!inviteCode) goto('/')
    }}
  />
{:else if status && status.initialized && !identityState.identity}
  {#if showIdentityRecovery || recoveryToken}
    <IdentityRecoveryView
      token={recoveryToken}
      oncleartoken={() => {
        recoveryToken = readRecoveryTokenFromLocation()
      }}
      oncancel={() => {
        showIdentityRecovery = false
      }}
    />
  {:else}
    <LoginView
      mode="create"
      inviteGuildName={inviteMetadata?.guildName ?? inviteGuildNameHint}
      inviteGuildIconUrl={inviteMetadata?.guildIconUrl ?? null}
      inviteErrorMessage={inviteErrorMessage}
      onrecover={() => {
        showIdentityRecovery = true
      }}
      oncomplete={() => {
        showIdentityRecovery = false
        if (!inviteCode) goto('/')
      }}
    />
  {/if}
{:else if status && status.initialized && identityState.identity && identityState.authenticating}
  <main class="auth-page">
    <div class="auth-card space-y-4">
      <p class="text-center text-sm text-muted-foreground">Signing in...</p>
      <div class="h-2 w-full animate-pulse rounded bg-muted"></div>
      <div class="h-2 w-5/6 animate-pulse rounded bg-muted"></div>
      <div class="h-2 w-2/3 animate-pulse rounded bg-muted"></div>
    </div>
  </main>
{:else if status && status.initialized && identityState.identity && identityState.authError}
  <main class="auth-page">
    <div class="auth-card space-y-4">
      <p class="text-sm text-danger">{identityState.authError}</p>
      <button
        type="button"
        class="btn btn-primary w-full"
        onclick={() => void identityState.authenticate()}
      >
        {identityState.authError.startsWith('Signed out') ? 'Sign in' : 'Try again'}
      </button>
    </div>
  </main>
{:else}
  <main class="auth-page">
    <p class="text-center text-sm text-muted-foreground">Signing in...</p>
  </main>
{/if}

<ToastViewport />
