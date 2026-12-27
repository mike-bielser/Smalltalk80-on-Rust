"Host files for the Smalltalk-80 V2 image: a concrete file system for the
image's abstract File, FilePage and FileDirectory classes, beside the Alto
one (AltoFile, AltoFilePage, AltoFileDirectory). The files are the regular
files in one directory on the host, chosen when the VM starts; the VM refuses
names that would leave it. The primitives (150-161) are described in
crates/st80-vm/src/files.rs.

A page is 512 bytes of the file with no header: page n holds bytes
(n-1)*512+1 to n*512. A file of 0 to 512 bytes has one page."!

FilePage subclass: #HostFilePage
	instanceVariableNames: 'number size '
	classVariableNames: ''
	poolDictionaries: 'FilePool '
	category: 'Files-Host'!

!HostFilePage methodsFor: 'accessing'!
size
	"Answer the number of data bytes in the receiver."
	^size! !

!HostFilePage methodsFor: 'page accessing'!
address
	^number!
address: anInteger
	"Host pages have no disk address of their own."!
pageNumber
	^number!
pageNumber: anInteger
	number _ anInteger!
serialNumber: aByteArray
	"Host files have no serial numbers."! !

!HostFilePage methodsFor: 'page testing'!
dataSize
	^self class dataSize! !

!HostFilePage methodsFor: 'file/page/directory implementation'!
size: anInteger
	size _ anInteger! !

!HostFilePage class methodsFor: 'constants'!
dataSize
	"Answer the number of data bytes in a page."
	^512! !

File subclass: #HostFile
	instanceVariableNames: 'handle '
	classVariableNames: ''
	poolDictionaries: 'FilePool '
	category: 'Files-Host'!

!HostFile methodsFor: 'nonhomogeneous accessing'!
read: aPage
	"Read aPage from the file.  Answer nil if the file has no such page."

	| pn n |
	self ensureOpen.
	pn _ aPage pageNumber.
	(pn < 1 or: [pn > self lastPageNumber]) ifTrue: [^nil].
	n _ self primRead: handle page: pn pageSize: aPage dataSize into: aPage page.
	n isNil ifTrue: [^self fail: 'read:'].
	aPage size: n.
	^aPage!
write: aPage
	"Write the data of aPage, which may be the page after the last one."

	| pn |
	self ensureOpen.
	pn _ aPage pageNumber.
	(pn < 1 or: [pn > (self lastPageNumber + 1)]) ifTrue: [^self fail: 'write: page number'].
	(self primWrite: handle page: pn pageSize: aPage dataSize from: aPage page count: aPage size)
		isNil ifTrue: [^self fail: 'write:'].
	pn > lastPageNumber ifTrue: [lastPageNumber _ pn].
	^aPage! !

!HostFile methodsFor: 'file accessing'!
beSnapshotFile
	"Make the next snapshot be written to this file."

	(fileDirectory primSnapshotName: fileName) isNil
		ifTrue: [^self fail: 'beSnapshotFile'].
	^self!
endFile: aPage
	"Make aPage the last page of the file.  If aPage is nil, make the file empty."

	self ensureOpen.
	aPage isNil
		ifTrue:
			[(self primTruncate: handle page: 1 pageSize: HostFilePage dataSize size: 0)
				isNil ifTrue: [^self fail: 'endFile:'].
			lastPageNumber _ 1.
			^nil].
	self write: aPage.
	(self primTruncate: handle page: aPage pageNumber pageSize: aPage dataSize size: aPage size)
		isNil ifTrue: [^self fail: 'endFile:'].
	lastPageNumber _ aPage pageNumber.
	^aPage! !

!HostFile methodsFor: 'testing'!
characterSize
	| bytes |
	self ensureOpen.
	bytes _ self primSize: handle.
	bytes isNil ifTrue: [^self fail: 'characterSize'].
	^bytes! !

!HostFile methodsFor: 'file status'!
close
	"Give the host's handle back.  The file opens again when it is next used."

	handle isNil ifFalse:
		[self primClose: handle.
		handle _ nil]!
open
	self ensureOpen.
	self findLastPageNumber!
release
	self close! !

!HostFile methodsFor: 'error handling'!
errorString: anInteger
	^'host file error'!
fail: aString
	error _ 'the host refused (missing file, no permission, or a bad name)'.
	^self error: aString! !

!HostFile methodsFor: 'private'!
ensureOpen
	handle isNil ifTrue:
		[handle _ self primOpen: fileName.
		handle isNil ifTrue: [^self fail: 'open']]!
findLastPageNumber
	| bytes |
	bytes _ self characterSize.
	bytes = 0
		ifTrue: [lastPageNumber _ 1]
		ifFalse: [lastPageNumber _ bytes - 1 // HostFilePage dataSize + 1].
	^lastPageNumber!
pageClass
	^HostFilePage!
sameAsStoredFile
	^(fileDirectory primExists: fileName) == true! !

!HostFile methodsFor: 'primitives'!
primClose: anInteger
	<primitive: 156>
	^nil!
primOpen: aString
	"Answer a handle (a SmallInteger) on the file named aString, or nil."
	<primitive: 155>
	^nil!
primRead: anInteger page: pageNumber pageSize: pageSize into: aByteArray
	"Read page pageNumber into aByteArray.  Answer the number of bytes read, or nil."
	<primitive: 158>
	^nil!
primSize: anInteger
	"Answer the size of the file in bytes, or nil."
	<primitive: 157>
	^nil!
primTruncate: anInteger page: pageNumber pageSize: pageSize size: count
	"Cut the file off after count bytes of page pageNumber.  Answer nil on failure."
	<primitive: 160>
	^nil!
primWrite: anInteger page: pageNumber pageSize: pageSize from: aByteArray count: count
	"Write the first count bytes of aByteArray as page pageNumber.  Answer nil on failure."
	<primitive: 159>
	^nil! !

FileDirectory subclass: #HostFileDirectory
	instanceVariableNames: 'names position '
	classVariableNames: ''
	poolDictionaries: 'FilePool '
	category: 'Files-Host'!

!HostFileDirectory methodsFor: 'adding'!
addNew: aFile
	(self primCreate: aFile fileName) isNil
		ifTrue: [^aFile fail: 'cannot create'].
	^aFile! !

!HostFileDirectory methodsFor: 'removing'!
remove: aFile ifAbsentDo: aBlock
	"Remove aFile if the host has it, otherwise answer the value of aBlock.
	The inherited method passes whatever aBlock answers to removeOld: when it
	is not nil, such as the false that FileDirectory>>add: answers when it
	moves an existing file aside as name$ before making a new one, so
	newFileNamed: failed for a name that already existed."

	| found |
	found _ self find: aFile ifAbsentDo: [:f | nil].
	found isNil ifTrue: [^aBlock value: aFile].
	^self removeOld: found!
removeOld: aFile
	aFile release.
	(self primDelete: aFile fileName) isNil
		ifTrue: [^aFile fail: 'cannot delete'].
	^aFile! !

!HostFileDirectory methodsFor: 'enumerating'!
reset
	names _ self primNames.
	names isNil ifTrue: [names _ Array new: 0].
	position _ 0! !

!HostFileDirectory methodsFor: 'accessing'!
next
	position >= names size ifTrue: [^nil].
	position _ position + 1.
	^self initFileName: (names at: position)! !

!HostFileDirectory methodsFor: 'file accessing'!
checkName: aFileName fixErrors: aBoolean
	"Host file names have 1 to 100 characters: letters, digits and . - _ + $,
	not starting with a period."

	| name legal |
	name _ super checkName: aFileName fixErrors: aBoolean.
	legal _ WriteStream on: (String new: name size).
	name do:
		[:c | (c isLetter or: [c isDigit or: ['.-_+$' includes: c]])
			ifTrue: [legal nextPut: c]].
	legal _ legal contents.
	[legal isEmpty not and: [(legal at: 1) = $.]]
		whileTrue: [legal _ legal copyFrom: 2 to: legal size].
	legal size > 100 ifTrue: [legal _ legal copyFrom: 1 to: 100].
	(legal = name and: [name isEmpty not]) ifTrue: [^name].
	aBoolean ifFalse: [^self error: 'illegal file name: ', name].
	^legal!
fileClass
	^HostFile!
rename: aFile newName: newName
	| name |
	name _ self checkName: newName fixErrors: false.
	aFile release.
	(self primRename: aFile fileName to: name) isNil
		ifTrue: [^aFile fail: 'cannot rename'].
	aFile fileName: name! !

!HostFileDirectory methodsFor: 'file status'!
flush! !

!HostFileDirectory methodsFor: 'page accessing'!
allocateSN: aFile
	^ByteArray new: 4!
freePages
	"The host does not say; answer a large number of pages."
	^16000! !

!HostFileDirectory methodsFor: 'private'!
find: aFile ifAbsentDo: aBlock
	"Answer aFile, with its name checked, if the host has a file of that name."

	| fname |
	fname _ self checkNameOfFile: aFile.
	aFile fileName: fname.
	(self primExists: fname) == true ifTrue: [^aFile].
	^aBlock value: aFile! !

!HostFileDirectory methodsFor: 'primitives'!
primCreate: aString
	"Create an empty file named aString.  Answer nil if that fails."
	<primitive: 151>
	^nil!
primDelete: aString
	<primitive: 152>
	^nil!
primExists: aString
	<primitive: 150>
	^nil!
primNames
	"Answer an Array of the names of the files, or nil."
	<primitive: 154>
	^nil!
primRename: oldName to: newName
	<primitive: 153>
	^nil!
primSnapshotName: aString
	"Write the next snapshot to the file named aString."
	<primitive: 161>
	^nil! !

!HostFileDirectory class methodsFor: 'instance creation'!
new
	"Like AltoFileDirectory, use super new: FileDirectory class>>directory:directoryName:
	sends new, which would come back here."
	^(super new setDirectory: nil directoryName: 'host') open; yourself! !

"Use the host files: the setup from the System Workspace's 'Create File
System' section, with HostFileDirectory in place of AltoFileDirectory. The
changes file is created if it does not exist yet. An image already on host
files keeps its changes file: after Save As that file is named after the
image (snapshotFinal.changes, say), and switching to Smalltalk-80.changes
would leave the source of every method filed in since pointing into the
wrong file."
| changes |
changes _ 'Smalltalk-80.changes'.
((Disk isKindOf: HostFileDirectory)
		and: [SourceFiles notNil and: [(SourceFiles at: 2) notNil]])
	ifTrue:
		[changes _ (SourceFiles at: 2) name.
		changes last = $. ifTrue: [changes _ changes copyFrom: 1 to: changes size - 1]].
(HostFileDirectory new includesKey: 'Smalltalk-80.sources')
	ifTrue:
		[Disk _ HostFileDirectory new.
		SourceFiles _ Array new: 2.
		SourceFiles at: 1 put: (FileStream oldFileNamed: 'Smalltalk-80.sources').
		SourceFiles at: 2 put: (FileStream fileNamed: changes).
		(SourceFiles at: 1) readOnly.
		Transcript show: 'Host files ready ('; show: changes; show: ').'; cr]
	ifFalse:
		[Transcript show: 'No Smalltalk-80.sources in the files directory.'; cr]!
