import { describe, expect, it } from 'vitest'
import { pickDropped, pickPasted } from './intake'

const file = (name: string, type = '') => new File([new Uint8Array([1, 2, 3])], name, { type })
const clipboard = (files: File[], types: string[]) => ({ files, types }) as unknown as DataTransfer

const png = file('shot.png', 'image/png')
const tiff = file('shot.tiff', 'image/tiff')
const heic = file('IMG_0001.HEIC') // Finder gives no MIME type for some; the name decides
const pdf = file('notes.pdf', 'application/pdf')

describe('pickPasted (LOG-14)', () => {
  it('no files: the editor pastes normally', () => {
    expect(pickPasted(clipboard([], ['text/plain']))).toBeNull()
  })

  it('files copied in Finder: their images, named; none of them images: a normal paste', () => {
    expect(pickPasted(clipboard([png, pdf, heic], ['Files', 'text/uri-list', 'text/plain']))).toEqual({ files: [png, heic], raw: false })
    expect(pickPasted(clipboard([pdf], ['Files', 'text/uri-list']))).toBeNull()
  })

  it('image data that comes with text pastes as text', () => {
    expect(pickPasted(clipboard([png], ['Files', 'text/plain']))).toBeNull()
  })

  it('raw image data: one image, unnamed, PNG before TIFF before anything else', () => {
    expect(pickPasted(clipboard([tiff, png], ['Files']))).toEqual({ files: [png], raw: true })
    expect(pickPasted(clipboard([heic, tiff], ['Files']))).toEqual({ files: [tiff], raw: true })
    expect(pickPasted(clipboard([heic], ['Files']))).toEqual({ files: [heic], raw: true })
    expect(pickPasted(clipboard([pdf], ['Files']))).toBeNull()
  })
})

describe('pickDropped (LOG-15)', () => {
  it('takes every image, by type or by name, and nothing else', () => {
    expect(pickDropped([pdf, png, heic])).toEqual({ files: [png, heic], raw: false })
  })

  it('no images: not taken', () => {
    expect(pickDropped([pdf])).toBeNull()
    expect(pickDropped([])).toBeNull()
  })
})
