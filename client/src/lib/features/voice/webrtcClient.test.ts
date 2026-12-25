import { afterEach, beforeEach, describe, expect, it, vi } from 'vitest'

import { VoiceWebRtcClient } from './webrtcClient'

class MockPeerConnection {
  static instances: MockPeerConnection[] = []

  localDescription: RTCSessionDescription | null = null

  remoteDescription: RTCSessionDescription | null = null

  connectionState: RTCPeerConnectionState = 'new'

  onconnectionstatechange: (() => void) | null = null

  onicecandidate: ((event: RTCPeerConnectionIceEvent) => void) | null = null

  ontrack: ((event: RTCTrackEvent) => void) | null = null

  addTrack = vi.fn()

  setRemoteDescription = vi.fn(
    async (description: RTCSessionDescriptionInit): Promise<void> => {
      this.remoteDescription = description as RTCSessionDescription
    },
  )

  createAnswer = vi.fn(
    async (): Promise<RTCSessionDescriptionInit> => ({
      type: 'answer',
      sdp: 'v=0\r\n',
    }),
  )

  setLocalDescription = vi.fn(
    async (description: RTCSessionDescriptionInit): Promise<void> => {
      this.localDescription = description as RTCSessionDescription
    },
  )

  addIceCandidate = vi.fn(async (): Promise<void> => {})

  close = vi.fn()

  constructor() {
    MockPeerConnection.instances.push(this)
  }
}

type MockAudioContextInstance = {
  close: ReturnType<typeof vi.fn>
  resume: ReturnType<typeof vi.fn>
  createMediaElementSource: ReturnType<typeof vi.fn>
  createGain: ReturnType<typeof vi.fn>
  gainNode: {
    gain: { value: number }
    connect: ReturnType<typeof vi.fn>
    disconnect: ReturnType<typeof vi.fn>
  }
}

const mockAudioContextInstances: MockAudioContextInstance[] = []

class MockAudioContext {
  destination = {} as AudioNode

  private readonly sourceNode = {
    connect: vi.fn(),
    disconnect: vi.fn(),
  }

  private readonly gainNode = {
    gain: { value: 1 },
    connect: vi.fn(),
    disconnect: vi.fn(),
  }

  createMediaElementSource = vi.fn(() => this.sourceNode)

  createGain = vi.fn(() => this.gainNode)

  resume = vi.fn(async () => {})

  close = vi.fn(async () => {})

  constructor() {
    mockAudioContextInstances.push({
      close: this.close,
      resume: this.resume,
      createMediaElementSource: this.createMediaElementSource,
      createGain: this.createGain,
      gainNode: this.gainNode,
    })
  }
}

function latestConnection(): MockPeerConnection {
  const connection = MockPeerConnection.instances.at(-1)
  if (!connection) {
    throw new Error('Expected RTCPeerConnection instance.')
  }
  return connection
}

const originalMediaDevices = Object.getOwnPropertyDescriptor(
  globalThis.navigator,
  'mediaDevices',
)

function setMediaDevices(getUserMedia: () => Promise<MediaStream>): void {
  Object.defineProperty(globalThis.navigator, 'mediaDevices', {
    configurable: true,
    value: { getUserMedia },
  })
}

describe('VoiceWebRtcClient', () => {
  beforeEach(() => {
    MockPeerConnection.instances = []
    mockAudioContextInstances.length = 0
    vi.stubGlobal(
      'RTCPeerConnection',
      MockPeerConnection as unknown as typeof RTCPeerConnection,
    )
  })

  afterEach(() => {
    vi.restoreAllMocks()
    vi.unstubAllGlobals()
    if (originalMediaDevices) {
      Object.defineProperty(
        globalThis.navigator,
        'mediaDevices',
        originalMediaDevices,
      )
      return
    }
    Reflect.deleteProperty(globalThis.navigator, 'mediaDevices')
  })

  it('attaches the microphone once and answers subsequent offers on the same connection', async () => {
    const sendSignal = vi.fn(() => true)
    const audioTrack = {
      stop: vi.fn(),
      readyState: 'live',
      enabled: true,
    } as unknown as MediaStreamTrack
    const mediaStream = {
      getAudioTracks: () => [audioTrack],
      getTracks: () => [audioTrack],
    } as unknown as MediaStream
    const getUserMedia = vi.fn(async () => mediaStream)
    setMediaDevices(getUserMedia)
    vi.stubGlobal('AudioContext', undefined)

    const client = new VoiceWebRtcClient(sendSignal)
    await client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\n',
      vi.fn(),
    )

    const connection = latestConnection()
    expect(getUserMedia).toHaveBeenCalledWith({ audio: true })
    expect(connection.addTrack).toHaveBeenCalledWith(audioTrack, mediaStream)
    expect(sendSignal).toHaveBeenCalledWith('c_voice_answer', {
      guild_slug: 'lobby',
      channel_slug: 'voice-room',
      sdp: 'v=0',
      sdp_type: 'answer',
    })
    client.setMuted(true)
    expect(audioTrack.enabled).toBe(false)
    await client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\nnew offer',
      vi.fn(),
    )
    expect(MockPeerConnection.instances).toEqual([connection])
    expect(connection.setRemoteDescription).toHaveBeenLastCalledWith({
      type: 'offer',
      sdp: 'v=0\r\nnew offer',
    })
    expect(connection.addTrack).toHaveBeenCalledTimes(1)
    expect(getUserMedia).toHaveBeenCalledTimes(1)
    expect(sendSignal).toHaveBeenCalledTimes(2)
    expect(audioTrack.enabled).toBe(false)
    client.setMuted(false)
    expect(audioTrack.enabled).toBe(true)

    client.close()
    expect(audioTrack.stop).toHaveBeenCalledTimes(1)
  })

  it('releases the microphone when closed before getting it', async () => {
    const sendSignal = vi.fn(() => true)
    const audioTrack = { stop: vi.fn() } as unknown as MediaStreamTrack
    let grantMicrophone = (_stream: MediaStream): void => {}
    setMediaDevices(
      () =>
        new Promise((resolve) => {
          grantMicrophone = resolve
        }),
    )

    const client = new VoiceWebRtcClient(sendSignal)
    const applied = client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\n',
      vi.fn(),
    )
    client.close()
    grantMicrophone({
      getAudioTracks: () => [audioTrack],
      getTracks: () => [audioTrack],
    } as unknown as MediaStream)
    await applied

    expect(audioTrack.stop).toHaveBeenCalledTimes(1)
    expect(MockPeerConnection.instances).toHaveLength(0)
    expect(sendSignal).not.toHaveBeenCalled()
  })

  it('drops the answer and its errors when closed while negotiating', async () => {
    const sendSignal = vi.fn(() => true)
    const audioTrack = { stop: vi.fn() } as unknown as MediaStreamTrack
    setMediaDevices(
      async () =>
        ({
          getAudioTracks: () => [audioTrack],
          getTracks: () => [audioTrack],
        }) as unknown as MediaStream,
    )
    vi.stubGlobal('AudioContext', undefined)
    const client = new VoiceWebRtcClient(sendSignal)
    const applyOffer = () =>
      client.applyOffer(
        { guildSlug: 'lobby', channelSlug: 'voice-room' },
        'v=0\r\n',
        vi.fn(),
      )

    for (const fails of [false, true]) {
      vi.stubGlobal(
        'RTCPeerConnection',
        class extends MockPeerConnection {
          createAnswer = vi.fn(async () => {
            client.close()
            if (fails) throw new Error('The peer connection is closed.')
            return { type: 'answer' as const, sdp: 'v=0\r\n' }
          })
        },
      )
      await expect(applyOffer()).resolves.toBeUndefined()
    }
    expect(sendSignal).not.toHaveBeenCalled()
  })

  it('applies candidates trickled before and after the offer is applied', async () => {
    const audioTrack = { stop: vi.fn(), enabled: true }
    const mediaStream = {
      getAudioTracks: () => [audioTrack],
      getTracks: () => [audioTrack],
    } as unknown as MediaStream
    let grantMicrophone: (stream: MediaStream) => void = () => {}
    setMediaDevices(
      () =>
        new Promise((resolve) => {
          grantMicrophone = resolve
        }),
    )
    vi.stubGlobal('AudioContext', undefined)
    const hostCandidate = {
      candidate: 'candidate:1 1 udp 2130706431 192.0.2.1 40000 typ host',
      sdpMid: null,
      sdpMLineIndex: 0,
    }
    const serverReflexiveCandidate = {
      candidate:
        'candidate:2 1 udp 1694498815 203.0.113.7 40000 typ srflx raddr 192.0.2.1 rport 40000',
      sdpMid: null,
      sdpMLineIndex: 0,
    }

    const client = new VoiceWebRtcClient(vi.fn(() => true))
    const offerApplied = client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\n',
      vi.fn(),
    )
    await client.addRemoteCandidate(hostCandidate)
    grantMicrophone(mediaStream)
    await offerApplied

    const connection = latestConnection()
    expect(connection.addIceCandidate.mock.calls).toEqual([[hostCandidate]])

    await client.addRemoteCandidate(serverReflexiveCandidate)
    expect(connection.addIceCandidate).toHaveBeenLastCalledWith(
      serverReflexiveCandidate,
    )

    client.close()
  })

  it('applies 0..100 participant volume via media element volume', async () => {
    const sendSignal = vi.fn(() => true)
    const audioTrack = {
      stop: vi.fn(),
      readyState: 'live',
      enabled: true,
    } as unknown as MediaStreamTrack
    const mediaStream = {
      getAudioTracks: () => [audioTrack],
      getTracks: () => [audioTrack],
    } as unknown as MediaStream
    const getUserMedia = vi.fn(async () => mediaStream)
    setMediaDevices(getUserMedia)
    vi.stubGlobal('AudioContext', undefined)
    const remoteAudioElement = {
      autoplay: false,
      playsInline: false,
      muted: false,
      volume: 1,
      srcObject: null as MediaStream | null,
      play: vi.fn(async () => {}),
      pause: vi.fn(),
    } as unknown as HTMLAudioElement
    const audioCtor = vi.fn(function MockAudio() {
      return remoteAudioElement
    })
    vi.stubGlobal('Audio', audioCtor as unknown as typeof Audio)

    const client = new VoiceWebRtcClient(sendSignal)
    await client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\n',
      vi.fn(),
    )

    client.syncParticipantBindings([
      { userId: 'user-remote', audioStreamId: 'remote-stream' },
    ])

    const connection = latestConnection()
    const remoteStream = Object.assign(new EventTarget(), {
      id: 'remote-stream',
    })
    connection.ontrack?.({
      streams: [remoteStream],
    } as unknown as RTCTrackEvent)

    client.setParticipantVolume('user-remote', 40)
    expect(remoteAudioElement.volume).toBeCloseTo(0.4)
  })

  it('applies >100 participant volume via gain node and cleans up audio resources', async () => {
    const sendSignal = vi.fn(() => true)
    const audioTrack = {
      stop: vi.fn(),
      readyState: 'live',
      enabled: true,
    } as unknown as MediaStreamTrack
    const mediaStream = {
      getAudioTracks: () => [audioTrack],
      getTracks: () => [audioTrack],
    } as unknown as MediaStream
    const getUserMedia = vi.fn(async () => mediaStream)
    setMediaDevices(getUserMedia)
    vi.stubGlobal('AudioContext', undefined)
    const remoteAudioElement = {
      autoplay: false,
      playsInline: false,
      muted: false,
      volume: 1,
      srcObject: null as MediaStream | null,
      play: vi.fn(async () => {}),
      pause: vi.fn(),
    } as unknown as HTMLAudioElement
    const audioCtor = vi.fn(function MockAudio() {
      return remoteAudioElement
    })
    vi.stubGlobal('Audio', audioCtor as unknown as typeof Audio)

    const client = new VoiceWebRtcClient(sendSignal)
    await client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\n',
      vi.fn(),
    )
    client.syncParticipantBindings([
      { userId: 'user-remote', audioStreamId: 'remote-stream' },
    ])

    const connection = latestConnection()
    const remoteStream = Object.assign(new EventTarget(), {
      id: 'remote-stream',
    })
    connection.ontrack?.({
      streams: [remoteStream],
    } as unknown as RTCTrackEvent)

    vi.stubGlobal(
      'AudioContext',
      MockAudioContext as unknown as typeof AudioContext,
    )
    client.setParticipantVolume('user-remote', 150)

    expect(remoteAudioElement.volume).toBe(1)
    const gainContextInstance = mockAudioContextInstances.at(-1)
    expect(gainContextInstance).toBeDefined()
    expect(gainContextInstance?.gainNode.gain.value).toBeCloseTo(1.5)

    client.close()
    expect(remoteAudioElement.pause).toHaveBeenCalledTimes(1)
    expect(remoteAudioElement.srcObject).toBeNull()
    expect(gainContextInstance?.close).toHaveBeenCalledTimes(1)
  })

  it('applies deafen state to tracked remote audio elements', async () => {
    const sendSignal = vi.fn(() => true)
    const audioTrack = {
      stop: vi.fn(),
      readyState: 'live',
      enabled: true,
    } as unknown as MediaStreamTrack
    const mediaStream = {
      getAudioTracks: () => [audioTrack],
      getTracks: () => [audioTrack],
    } as unknown as MediaStream
    const getUserMedia = vi.fn(async () => mediaStream)
    setMediaDevices(getUserMedia)
    vi.stubGlobal('AudioContext', undefined)
    const remoteAudioElement = {
      autoplay: false,
      playsInline: false,
      muted: false,
      volume: 1,
      srcObject: null as MediaStream | null,
      play: vi.fn(async () => {}),
      pause: vi.fn(),
    } as unknown as HTMLAudioElement
    const audioCtor = vi.fn(function MockAudio() {
      return remoteAudioElement
    })
    vi.stubGlobal('Audio', audioCtor as unknown as typeof Audio)

    const client = new VoiceWebRtcClient(sendSignal)
    await client.applyOffer(
      { guildSlug: 'lobby', channelSlug: 'voice-room' },
      'v=0\r\n',
      vi.fn(),
    )

    const connection = latestConnection()
    const remoteStream = Object.assign(new EventTarget(), {
      id: 'remote-stream',
    })
    connection.ontrack?.({
      streams: [remoteStream],
    } as unknown as RTCTrackEvent)

    expect(audioCtor).toHaveBeenCalledTimes(1)
    expect(remoteAudioElement.srcObject).toBe(remoteStream)
    client.setDeafened(true)
    expect(remoteAudioElement.muted).toBe(true)
    client.setDeafened(false)
    expect(remoteAudioElement.muted).toBe(false)

    remoteStream.dispatchEvent(new Event('removetrack'))
    expect(remoteAudioElement.pause).toHaveBeenCalledTimes(1)
    expect(remoteAudioElement.srcObject).toBeNull()
    client.close()
    expect(remoteAudioElement.pause).toHaveBeenCalledTimes(1)
  })

  it('fails fast when microphone access is unavailable', async () => {
    Object.defineProperty(globalThis.navigator, 'mediaDevices', {
      configurable: true,
      value: undefined,
    })
    const client = new VoiceWebRtcClient(vi.fn(() => true))

    await expect(
      client.applyOffer(
        { guildSlug: 'lobby', channelSlug: 'voice-room' },
        'v=0\r\n',
        vi.fn(),
      ),
    ).rejects.toThrow('Microphone access is unavailable in this browser.')
    expect(MockPeerConnection.instances).toHaveLength(0)
  })
})
