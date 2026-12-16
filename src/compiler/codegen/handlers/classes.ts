import { isPrivateMember } from '../../analysis'
import * as ts from 'typescript'

import { FunctionTypes, OpCode, SpecialVariable } from '../../shared'
import { generateFunctionDefinitionWithStackName, getExpectedArgumentCount } from './functions'
import { generateEnterScope, markInternals, op } from '../helpers'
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

    const ctorMember = node.members.find(isRuntimeConstructor)

    const res: Segment = []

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
        }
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
        res.push(op(OpCode.UndefinedLiteral))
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
    res.push(op(OpCode.CreateClass))

    const privateNames = new Set<string>()
    for (const member of node.members) {
        if (!isPrivateMember(member) || privateNames.has(member.name.text)) continue
        privateNames.add(member.name.text)
        res.push(op(OpCode.Literal, 2, ['[' + member.name.text + ']']), op(OpCode.CreatePrivateName))
    }

    for (const member of node.members) {
        if (isRuntimeConstructor(member)) continue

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
                op(OpCode.DefineClassField),
            )
        } else if (isEmittedMethodLikeMember(member)) {
            if (isPrivateMember(member)) {
                res.push(
                    op(OpCode.Literal, 2, [member.name.text]),
                    op(OpCode.Duplicate),
                    ...generateFunctionDefinitionWithStackName(member),
                    op(OpCode.Literal, 2, [isStatic ? 1 : 0]),
                    op(OpCode.DefinePrivateMethod),
                )
                continue
            }
            res.push(op(OpCode.Duplicate))
            if (!isStatic) {
                res.push(
                    op(OpCode.Literal, 2, ['prototype']),
                    op(OpCode.Get)
                )
            }

            if (ts.isConstructorDeclaration(member)) {
                res.push(op(OpCode.Literal, 2, ['constructor']))
            } else if (ts.isComputedPropertyName(member.name)) {
                res.push(...ctx.generate(member.name.expression, flag))
                res.push(op(OpCode.ToPropertyKey))
            } else if (ts.isIdentifier(member.name)) {
                res.push(op(OpCode.Literal, 2, [member.name.text]))
            } else if (ts.isStringLiteral(member.name) || ts.isNumericLiteral(member.name) || ts.isBigIntLiteral(member.name)) {
                res.push(op(OpCode.Literal, 2, [getStaticPropertyName(member.name)]))
            } else {
                throw new Error('unsupported class member name')
            }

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
            res.push(op(OpCode.SetInitialized))
        }
    }

    if (node.members.some(member => ts.isClassStaticBlockDeclaration(member) || (ts.isPropertyDeclaration(member) && isStaticClassElement(member)))) {
        res.push(op(OpCode.InitializeStaticElements))
    }

    if (hasClassScope) {
        res.push(op(OpCode.LeaveScope))
    }

    return res
}

export function generateClasses(node: ts.Node, flag: number, ctx: CodegenContext): Segment | undefined {
    if (!ts.isClassDeclaration(node) && !ts.isClassExpression(node)) {
        return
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
