export interface Revision {
	version: number
	text: string
}
export interface OpenDocument extends Revision {
	name: string
	readOnly: boolean
}
export interface DocumentPort {
	get(): Promise<OpenDocument>
	replace(version: number, text: string): Promise<{ version: number }>
	onChange(listener: (next: Revision) => void): void
}
interface Callbacks {
	load: (value: OpenDocument) => void
	blocked: (reason: string) => void
}

// Only one replace may be in flight. Keep the latest local draft while an
// acknowledgement is pending. Never retry against an unseen revision.
export class DocumentSession {
	private port: DocumentPort
	private events: Callbacks
	private base?: OpenDocument
	private incoming?: Revision
	private sending?: Promise<void>
	private draft = ''
	private blocked = false

	constructor(port: DocumentPort, events: Callbacks) {
		this.port = port
		this.events = events
		port.onChange((value) => {
			if (value.version <= (this.base?.version ?? -1) || value.version <= (this.incoming?.version ?? -1))
				return
			this.incoming = value
			if (this.base && !this.sending && !this.blocked) this.acceptExternal()
		})
	}
	async reload() {
		await this.sending
		const value = await this.port.get()
		const current =
			this.incoming && this.incoming.version > value.version ? { ...value, ...this.incoming } : value
		this.incoming = undefined
		this.blocked = false
		this.load(current)
	}
	private load(value: OpenDocument) {
		try {
			this.events.load(value)
		} catch (error) {
			if (!this.base) throw error
			this.stop('无法解析外部修改，已暂停同步。请在文本编辑器中检查最新内容。')
			return
		}
		this.base = value
		this.draft = value.text
	}
	private acceptExternal() {
		const value = this.incoming
		if (!this.base || !value) return
		this.incoming = undefined
		if (value.version <= this.base.version) return
		if (this.draft !== this.base.text && this.draft !== value.text) {
			this.stop('文档已在其他编辑器中改动。当前草稿已保留，自动同步已暂停。')
			return
		}
		if (value.text !== this.draft) this.load({ ...this.base, ...value })
		else this.base = { ...this.base, ...value }
	}
	private stop(reason: string) {
		this.blocked = true
		this.events.blocked(reason)
	}
	change(text: string) {
		if (!this.base || this.base.readOnly || this.blocked) return
		this.draft = text
		if (!this.sending)
			this.sending = this.send().finally(() => {
				this.sending = undefined
				if (!this.blocked) this.acceptExternal()
				if (this.pending) this.change(this.draft)
			})
	}
	private async send() {
		try {
			while (this.base && this.draft !== this.base.text && !this.blocked) {
				const text = this.draft
				const { version } = await this.port.replace(this.base.version, text)
				this.base = { ...this.base, version, text }
				this.acceptExternal()
			}
		} catch (error) {
			this.stop(
				error instanceof Error && error.message === 'stale'
					? '文档版本已变化。当前草稿已保留，请先另存再读取最新版本。'
					: '未能将草稿同步到 OpenIDEA。请先另存草稿。',
			)
		}
	}
	get pending() {
		return !this.blocked && !!this.base && this.base.text !== this.draft
	}
	async synced() {
		while (this.sending) await this.sending
		return !this.blocked
	}
}
