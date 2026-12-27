import { isPrivateMember } from '../../analysis'
import * as ts from 'typescript'

import { FunctionTypes, OpCode, SpecialVariable } from '../../shared'
import { generateFunctionDefinitionWithStackName, getExpectedArgumentCount } from './functions'
import { generateEnterScope, generateSetStrict, isStrictRoot, markInternals, op } from '../helpers'
import type { CodegenContext } from '../context'
import type { Segment } from '../types'

function getBigIntPropertyName(name: ts.BigIntLiteral): string {
    return BigInt(name.text.slice(0, -1).replace(/_/g, '')).toString()
}

function getStaticPropertyName(name: ts.Identifier | ts.StringLiteralLike | ts.NumericLiteral | ts.BigIntLiteral): string {
    if (ts.isIdentifier(name) || ts.isStringLiteralLike(name)) {
        return name.text
    }
    if (ts.isBigIntLiteral(name)) {
        return getBigIntPropertyName(name)
    }
    return String(Number(name.text))
}

function isStaticClassElement(member: ts.ClassElement): boolean {
    return ts.canHaveModifiers(member)
        && ts.getModifiers(member)?.some((modifier) => modifier.kind === ts.SyntaxKind.StaticKeyword) === true
}

function generateInitializer(member: ts.PropertyDeclaration | ts.ClassStaticBlockDeclaration): Segment {
    return [
        op(OpCode.Literal, 2, ['']),
        op(OpCode.Literal, 2, [0]),
        op(OpCode.NodeOffset, 2, [member]),
        op(OpCode.NodeOffset, 2, [member, 'bodyStart']),
        op(OpCode.NodeFunctionType, 2, [member]),
        op(OpCode.DefineFunction),
    ]
}

function isRuntimeConstructor(member: ts.ClassElement): member is ts.ConstructorDeclaration {
    return ts.isConstructorDeclaration(member) && !isStaticClassElement(member)
}

function isEmittedMethodLikeMember(
    member: ts.ClassElement
): member is ts.MethodDeclaration | ts.GetAccessorDeclaration | ts.SetAccessorDeclaration | ts.ConstructorDeclaration {
    return ts.isMethodDeclaration(member)
        || ts.isGetAccessorDeclaration(member)
        || ts.isSetAccessorDeclaration(member)
        || (ts.isConstructorDeclaration(member) && isStaticClassElement(member))
}

function generateMemberKey(name: ts.PropertyName | undefined, flag: number, ctx: CodegenContext): Segment {
    if (!name) return [op(OpCode.Literal, 2, ['constructor'])]
    if (ts.isComputedPropertyName(name)) return [...ctx.generate(name.expression, flag), op(OpCode.ToPropertyKey)]
    return [op(OpCode.Literal, 2, [ts.isPrivateIdentifier(name) ? name.text : getStaticPropertyName(name)])]
}

function decoratorsOf(node: ts.Node) {
    return ts.canHaveDecorators(node) ? ts.getDecorators(node) ?? [] : []
}

function generateDecorators(node: ts.Node, flag: number, ctx: CodegenContext): Segment {
    const result: Segment = []
    const decorators = decoratorsOf(node)
    for (const decorator of decorators) {
        const expr = ctx.extractQuote(decorator.expression)
        if (ts.isPropertyAccessExpression(expr) || ts.isElementAccessExpression(expr)) {
            result.push(...ctx.generateLeft(expr, flag), op(OpCode.GetKeepCtx), op(OpCode.Swap), op(OpCode.Pop))
        } else {
            result.push(op(OpCode.UndefinedLiteral), ...ctx.generate(expr, flag))
        }
    }
    result.push(op(OpCode.Literal, 2, [decorators.length]), op(OpCode.Literal, 2, [ts.isClassLike(node) ? 1 : 0]), op(OpCode.CollectDecorators))
    return result
}

/** Whether an expression does the same in strict and in sloppy code */
function isSameInSloppyCode(node: ts.Expression): boolean {
    if (ts.isPropertyAccessExpression(node)) return ts.isIdentifier(node.name) && isSameInSloppyCode(node.expression)
    return ts.isIdentifier(node) || ts.isStringLiteralLike(node) || ts.isNumericLiteral(node)
        || node.kind === ts.SyntaxKind.NullKeyword || node.kind === ts.SyntaxKind.ThisKeyword
}

export function generateClassValue(
    node: ts.ClassDeclaration | ts.ClassExpression,
    flag: number,
    ctx: CodegenContext,
    nameOverride?: string,
    nameFromStack: boolean = false
): Segment {
    const className = nameOverride ?? node.name?.text ?? ''
    const usesStackName = nameFromStack && node.name == null
    const extendsClause = node.heritageClauses?.find(
        (clause: ts.HeritageClause) => clause.token === ts.SyntaxKind.ExtendsKeyword
    )
    const superExpr = extendsClause?.types[0]?.expression
    const hasSuper = superExpr !== undefined
    const classBindingName = node.name?.text
    const classBindingAccess = classBindingName != null && node.name != null
        ? ctx.tryResolveStaticAccess(node.name, classBindingName)
        : null
    const hasClassScope = classBindingName != null || hasSuper || node.members.some(isPrivateMember)

    const decorated = decoratorsOf(node).length > 0 || node.members.some(m => decoratorsOf(m).length > 0)
    const ctorMember = node.members.find(isRuntimeConstructor)

    // All parts of a class are strict code, whatever the code around it is
    const switchesToStrict = (
        decorated
        || (superExpr !== undefined && !isSameInSloppyCode(superExpr))
        || node.members.some(({ name }) => name && ts.isComputedPropertyName(name) && !isSameInSloppyCode(name.expression))
    ) && !isStrictRoot(ctx.parentMap.get(node)!.node, ctx.parentMap, ctx.withStrict)

    const res: Segment = switchesToStrict ? generateSetStrict(true) : []

    if (hasClassScope) {
        res.push(...generateEnterScope(node, ctx.scopes, ctx.getVariableRuntimeName))
    }

    if (classBindingName != null) {
        if (classBindingAccess != null) {
            res.push(
                ...markInternals([
                    ...ctx.generateStaticAccessOps(classBindingAccess),
                    op(OpCode.FreezeVariableStatic),
                ])
            )
        } else {
            res.push(
                op(OpCode.GetRecord),
                op(OpCode.Literal, 2, [classBindingName]),
                op(OpCode.FreezeVariable)
            )
            if (decorated) res.push(op(OpCode.Pop), op(OpCode.Pop))
        }
    }

    if (decorated) {
        res.push(...generateDecorators(node, flag, ctx))
        if (usesStackName) res.push(op(OpCode.Swap))
    }

    if (hasSuper) {
        res.push(
            op(OpCode.GetRecord),
            op(OpCode.Literal, 2, [SpecialVariable.Super]),
            ...ctx.generate(superExpr!, flag),
            op(OpCode.SetInitialized),
            op(OpCode.Pop)
        )
    }

    if (ctorMember) {
        if (usesStackName) {
            res.push(op(OpCode.Duplicate))
        } else {
            res.push(op(OpCode.Literal, 2, [className]))
        }
        res.push(
            op(OpCode.Literal, 2, [getExpectedArgumentCount(ctorMember)]),
            op(OpCode.NodeOffset, 2, [ctorMember]),
            op(OpCode.NodeOffset, 2, [ctorMember, 'bodyStart']),
            op(OpCode.Literal, 2, [hasSuper ? FunctionTypes.DerivedConstructor : FunctionTypes.Constructor]),
            op(OpCode.DefineFunction)
        )
    } else {
        // Tells a class that extends `undefined`, which is an error, from one that extends nothing
        res.push(op(hasSuper ? OpCode.NullLiteral : OpCode.UndefinedLiteral))
    }

    if (hasSuper) {
        res.push(
            op(OpCode.GetRecord),
            op(OpCode.Literal, 2, [SpecialVariable.Super]),
            op(OpCode.Get)
        )
    } else {
        res.push(op(OpCode.UndefinedLiteral))
    }

    res.push(usesStackName ? op(OpCode.UndefinedLiteral) : op(OpCode.Literal, 2, [className]))
    const createClassOp = op(OpCode.CreateClass)
    createClassOp.classNode = node
    if (ctorMember) createClassOp.classCtor = ctorMember
    res.push(createClassOp)
    if (decorated) res.push(op(OpCode.Literal, 2, [usesStackName ? 1 : 0]), op(OpCode.BeginDecorators))

    const privateNames = new Set<string>()
    for (const member of node.members) {
        if (!isPrivateMember(member) || privateNames.has(member.name.text)) continue
        privateNames.add(member.name.text)
        res.push(op(OpCode.Literal, 2, ['[' + member.name.text + ']']), op(OpCode.CreatePrivateName))
    }

    for (const member of node.members) {
        const hasDecorators = decoratorsOf(member).length > 0
        if (isRuntimeConstructor(member)) {
            if (hasDecorators) throw new SyntaxError('Cannot decorate a constructor')
            continue
        }
        if (hasDecorators) res.push(...generateDecorators(member, flag, ctx))

        const isStatic = isStaticClassElement(member)

        if (ts.isClassStaticBlockDeclaration(member)) {
            res.push(
                ...generateInitializer(member),
                op(OpCode.DefineStaticBlock),
            )
        } else if (ts.isPropertyDeclaration(member)) {
            if (ts.isComputedPropertyName(member.name)) {
                res.push(...ctx.generate(member.name.expression, flag), op(OpCode.ToPropertyKey))
            } else {
                const key = ts.isPrivateIdentifier(member.name) ? '[' + member.name.text + ']' : getStaticPropertyName(member.name)
                res.push(op(OpCode.Literal, 2, [key]))
            }
            res.push(
                op(OpCode.Literal, 2, [isPrivateMember(member) ? 1 : 0]),
                ...generateInitializer(member),
                op(OpCode.Literal, 2, [isStatic ? 1 : 0]),
                op(ts.isAutoAccessorPropertyDeclaration(member) ? OpCode.DefineAutoAccessor : OpCode.DefineClassField),
            )
        } else if (isEmittedMethodLikeMember(member)) {
            const privateMethod = isPrivateMember(member)
            if (privateMethod || hasDecorators) {
                res.push(...generateMemberKey(member.name, flag, ctx))
                res.push(op(OpCode.Duplicate), ...generateFunctionDefinitionWithStackName(member),
                    op(OpCode.Literal, 2, [isStatic ? 1 : 0]), op(privateMethod ? OpCode.DefinePrivateMethod : OpCode.DefineDecoratedMethod))
                continue
            }
            res.push(op(OpCode.Duplicate))
            if (!isStatic) {
                res.push(
                    op(OpCode.Literal, 2, ['prototype']),
                    op(OpCode.Get)
                )
            }

            res.push(...generateMemberKey(member.name, flag, ctx))
            res.push(op(OpCode.Duplicate))
            res.push(...generateFunctionDefinitionWithStackName(member))

            if (ts.isGetAccessorDeclaration(member)) {
                res.push(op(OpCode.Literal, 2, [0]))
                res.push(op(OpCode.DefineGetter))
            } else if (ts.isSetAccessorDeclaration(member)) {
                res.push(op(OpCode.Literal, 2, [0]))
                res.push(op(OpCode.DefineSetter))
            } else {
                res.push(op(OpCode.Literal, 2, [0]))
                res.push(op(OpCode.DefineMethod))
            }

            res.push(op(OpCode.Pop))
        }
    }

    if (decorated) res.push(op(OpCode.ApplyDecorators))

    // Computed names run with the class binding in the TDZ. Only after all
    // methods are installed may static initializers observe the constructor.
    if (classBindingName != null) {
        if (classBindingAccess != null) {
            res.push(
                op(OpCode.Duplicate),
                ...ctx.generateStaticAccessOps(classBindingAccess),
                op(OpCode.SetInitializedStatic),
                op(OpCode.Pop)
            )
        } else {
            // Keep the original constructor beneath the decorated binding.
            if (decorated) res.push(op(OpCode.GetRecord), op(OpCode.Swap), op(OpCode.Literal, 2, [classBindingName]), op(OpCode.Swap))
            res.push(op(OpCode.SetInitialized))
        }
    }

    if (decorated) res.push(op(OpCode.FinishDecorators))
    else if (node.members.some(member => ts.isClassStaticBlockDeclaration(member) || (ts.isPropertyDeclaration(member) && isStaticClassElement(member)))) {
        res.push(op(OpCode.InitializeStaticElements))
    }

    if (hasClassScope) {
        res.push(op(OpCode.LeaveScope))
    }
    if (switchesToStrict) res.push(...generateSetStrict(false))

    return res
}

export function generateClasses(node: ts.Node, flag: number, ctx: CodegenContext): Segment | undefined {
    if (!ts.isClassDeclaration(node) && !ts.isClassExpression(node)) {
        return
    }

    if (ts.isClassDeclaration(node) && !node.name && ctx.anonymousDefault) {
        const res = generateClassValue(node, flag, ctx, 'default')
        const localName = ctx.anonymousDefault
        // The binding is written after the class scope is left, so resolve it from outside.
        const staticAccess = ctx.tryResolveStaticAccess(node.parent, localName)
        if (staticAccess) {
            return [
                ...res,
                ...ctx.generateStaticAccessOps(staticAccess),
                op(OpCode.SetInitializedStatic),
                op(OpCode.Pop)
            ]
        }
        const runtimeName = ctx.getVariableRuntimeName(node.parent, localName)
        return [
            op(OpCode.GetRecord),
            op(OpCode.Literal, 2, [runtimeName]),
            ...res,
            op(OpCode.SetInitialized),
            op(OpCode.Pop)
        ]
    }

    const res = generateClassValue(node, flag, ctx)

    if (ts.isClassDeclaration(node) && node.name) {
        return [
            ...ctx.generateLeft(node.name, flag),
            ...res,
            op(OpCode.SetInitialized),
            op(OpCode.Pop)
        ]
    }

    return res
}
