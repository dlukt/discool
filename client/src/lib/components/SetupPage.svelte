<script lang="ts">
import {
  ApiError,
  type InstanceStatus,
  type SetupRequest,
  submitSetup,
} from '$lib/api'

type Props = {
  oncomplete?: (status: InstanceStatus) => void
}

let { oncomplete }: Props = $props()

const avatarColors = [
  { name: 'Blue', value: '#3b82f6', className: 'bg-blue-500' },
  { name: 'Red', value: '#ef4444', className: 'bg-red-500' },
  { name: 'Green', value: '#22c55e', className: 'bg-green-500' },
  { name: 'Amber', value: '#f59e0b', className: 'bg-amber-500' },
  { name: 'Purple', value: '#8b5cf6', className: 'bg-violet-500' },
  { name: 'Pink', value: '#ec4899', className: 'bg-pink-500' },
  { name: 'Cyan', value: '#06b6d4', className: 'bg-cyan-500' },
  { name: 'Orange', value: '#f97316', className: 'bg-orange-500' },
] as const

type AvatarColorValue = (typeof avatarColors)[number]['value']

let adminUsername = $state('')
let avatarColor = $state<AvatarColorValue>(avatarColors[0].value)
let instanceName = $state('')
let instanceDescription = $state('')
let discoveryEnabled = $state(true)

let submitting = $state(false)
let serverError = $state<string | null>(null)

let adminUsernameError = $state<string | null>(null)
let instanceNameError = $state<string | null>(null)

let avatarButtons = $state<Array<HTMLButtonElement | null>>([])

function validateAdminUsername(): string | null {
  if (!adminUsername.trim()) return 'Username is required.'
  return null
}

function validateInstanceName(): string | null {
  if (!instanceName.trim()) return 'Instance name is required.'
  return null
}

function setAvatarColorIndex(index: number) {
  const len = avatarColors.length
  const next = ((index % len) + len) % len
  avatarColor = avatarColors[next].value
  avatarButtons[next]?.focus()
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function avatarColorClass(value: AvatarColorValue): string {
  return avatarColors.find((c) => c.value === value)?.className ?? 'bg-blue-500'
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
function onAvatarKeydown(event: KeyboardEvent, index: number) {
  switch (event.key) {
    case 'ArrowRight':
    case 'ArrowDown': {
      event.preventDefault()
      setAvatarColorIndex(index + 1)
      break
    }
    case 'ArrowLeft':
    case 'ArrowUp': {
      event.preventDefault()
      setAvatarColorIndex(index - 1)
      break
    }
    case 'Home': {
      event.preventDefault()
      setAvatarColorIndex(0)
      break
    }
    case 'End': {
      event.preventDefault()
      setAvatarColorIndex(avatarColors.length - 1)
      break
    }
  }
}

// biome-ignore lint/correctness/noUnusedVariables: Used in Svelte markup; Biome doesn't detect template usage.
async function onSubmit(event: SubmitEvent) {
  event.preventDefault()
  if (submitting) return
  if (serverError) serverError = null

  adminUsernameError = validateAdminUsername()
  instanceNameError = validateInstanceName()

  if (adminUsernameError || instanceNameError) return

  const payload: SetupRequest = {
    adminUsername: adminUsername.trim(),
    avatarColor,
    instanceName: instanceName.trim(),
    instanceDescription: instanceDescription.trim() || undefined,
    discoveryEnabled,
  }

  submitting = true
  try {
    const status = await submitSetup(payload)
    oncomplete?.(status)
  } catch (err) {
    if (err instanceof ApiError) {
      serverError = err.message
    } else if (err instanceof Error) {
      serverError = err.message
    } else {
      serverError = 'Unexpected error.'
    }
  } finally {
    submitting = false
  }
}
</script>

<main class="auth-page">
  <div class="auth-card flex-col gap-6">
    <header class="space-y-2">
      <p class="text-sm font-semibold text-mention">Discool</p>
      <h1 class="text-2xl font-bold text-heading">Set up your instance</h1>
      <p class="text-sm text-muted-foreground">
        Create the admin identity and configure basic settings.
      </p>
    </header>

    {#if serverError}
      <div
        class="notice notice-error"
        role="alert"
      >
        {serverError}
      </div>
    {/if}

    <form class="space-y-6" onsubmit={onSubmit} novalidate>
      <section class="space-y-4">
        <h2 class="text-sm font-semibold text-foreground">Admin identity</h2>

        <div class="space-y-2">
          <label class="text-sm font-medium" for="admin-username">Admin username</label>
          <input
            id="admin-username"
            class={`field ${adminUsernameError ? 'field-invalid' : ''}`}
            type="text"
      placeholder="Pick a username"
      bind:value={adminUsername}
      onblur={() => {
        adminUsernameError = validateAdminUsername()
      }}
      autocomplete="username"
      required
    />
          {#if adminUsernameError}
            <p class="text-sm text-danger">{adminUsernameError}</p>
          {/if}
        </div>

        <div class="space-y-2">
          <p class="text-sm font-medium">Avatar color</p>
          <div class="flex items-center gap-4">
            <div
              class={`flex h-10 w-10 items-center justify-center rounded-full text-sm font-semibold text-white ${avatarColorClass(avatarColor)}`}
              role="img"
              aria-label="Avatar preview"
             >
                {adminUsername.trim().slice(0, 1).toUpperCase() || '?'}
              </div>

              <div class="flex flex-wrap gap-2" role="radiogroup" aria-label="Avatar color picker">
                {#each avatarColors as color, i}
                  <button
                    type="button"
                    role="radio"
                    aria-checked={avatarColor === color.value}
                    tabindex={avatarColor === color.value ? 0 : -1}
                    class={`h-8 w-8 rounded-full border ${
                      avatarColor === color.value
                        ? 'border-white ring-2 ring-white'
                        : 'border-border'
                    } ${color.className}`}
                    aria-label={`Select ${color.name}`}
                    bind:this={avatarButtons[i]}
                    onclick={() => (avatarColor = color.value)}
                    onkeydown={(event) => onAvatarKeydown(event, i)}
                  ></button>
                {/each}
              </div>
          </div>
        </div>
      </section>

      <section class="space-y-4">
        <h2 class="text-sm font-semibold text-foreground">Instance settings</h2>

        <div class="space-y-2">
          <label class="text-sm font-medium" for="instance-name">Instance name</label>
          <input
            id="instance-name"
            class={`field ${instanceNameError ? 'field-invalid' : ''}`}
            type="text"
            placeholder="My Instance"
            bind:value={instanceName}
            onblur={() => {
              instanceNameError = validateInstanceName()
            }}
            required
          />
          {#if instanceNameError}
            <p class="text-sm text-danger">{instanceNameError}</p>
          {/if}
        </div>

        <div class="space-y-2">
          <label class="text-sm font-medium" for="instance-description">Description</label>
          <textarea
            id="instance-description"
            class="field"
            rows="3"
            placeholder="A short description of your instance"
            bind:value={instanceDescription}
          ></textarea>
        </div>

        <label class="flex items-start gap-3 text-sm">
          <input
            class="mt-1 h-4 w-4 accent-primary"
            type="checkbox"
            bind:checked={discoveryEnabled}
          />
          <span class="text-muted-foreground">
            Allow this instance to be discovered by others
          </span>
        </label>
      </section>

      <button
        type="submit"
        class="btn btn-primary w-full"
        disabled={submitting}
      >
        {submitting ? 'Setting up...' : 'Complete Setup'}
      </button>
    </form>
  </div>
</main>
